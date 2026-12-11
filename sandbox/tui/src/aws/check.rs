//! `beagle sandbox auth aws [--region <r>] [--profile <name>] <aws args…>`:
//! runs one `aws` command as the sandbox would, to check the setup by hand
//! (`sandbox/docs/aws-setup.md`). It loads the assumer key, assumes the
//! role through the same [`Sts`] path as a run (session
//! `sandbox-auth-check`, 15 minutes), and runs `aws` with only those
//! temporary keys: environment cleared, profile files `/dev/null`. With
//! `--profile` (SSO mode) the keys come from that profile's current login
//! through the same [`Export`] path as a run instead.

use std::ffi::OsString;
use std::io::Write;
use std::process::{Command, ExitCode};
use std::time::Duration;

use super::plan::Access;
use super::sso::{Export, SsoSession};
use super::store::load;
use super::sts::{Credentials, Session, Sts};
use crate::auth::SecretStore;

/// The id in the check's session name, `sandbox-auth-check`.
pub const CHECK_ID: &str = "auth-check";

/// `aws <args>` with the role's temporary keys and nothing else.
#[must_use]
pub fn command(creds: &Credentials, region: &str, args: &[OsString]) -> Command {
    let mut cmd = Command::new("aws");
    cmd.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    if let Some(home) = std::env::var_os("HOME") {
        cmd.env("HOME", home);
    }
    cmd.env("AWS_CONFIG_FILE", "/dev/null")
        .env("AWS_SHARED_CREDENTIALS_FILE", "/dev/null")
        .env("AWS_EC2_METADATA_DISABLED", "true")
        .env("AWS_STS_REGIONAL_ENDPOINTS", "regional")
        .env("AWS_PAGER", "")
        .env("AWS_REGION", region)
        .env("AWS_ACCESS_KEY_ID", &creds.access_key_id)
        .env("AWS_SECRET_ACCESS_KEY", &creds.secret_access_key)
        .env("AWS_SESSION_TOKEN", &creds.session_token)
        .args(args);
    cmd
}

/// Assumes the role and builds the `aws` command; the caller runs it.
///
/// # Errors
/// No stored key, or STS refused.
pub fn prepare(
    store: &dyn SecretStore,
    sts: &dyn Sts,
    region: &str,
    args: &[OsString],
) -> Result<Command, String> {
    let key = load(store)?;
    let access = Access {
        services: Vec::new(),
        regions: vec![region.to_owned()],
        s3_objects: false,
        profile: None,
    };
    let session = Session::start(sts, &key, CHECK_ID, &access, Duration::from_mins(15))?;
    Ok(command(&session.credentials, region, args))
}

/// SSO mode: exports `profile`'s keys as a run would and builds the `aws`
/// command with only those.
///
/// # Errors
/// Not logged in, or the login expired (with the login hint).
pub fn prepare_profile(
    export: &dyn Export,
    profile: &str,
    region: &str,
    args: &[OsString],
) -> Result<Command, String> {
    let session = SsoSession::start(export, profile, time::OffsetDateTime::now_utc())?;
    Ok(command(&session.credentials, region, args))
}

/// Runs the prepared command, passing through `aws`'s output and exit code.
pub fn run(prepared: Result<Command, String>, err: &mut dyn Write) -> ExitCode {
    let status = prepared.and_then(|mut cmd| {
        cmd.status()
            .map_err(|e| format!("could not run `aws` (install the AWS CLI v2): {e}"))
    });
    match status {
        Ok(s) => s
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from),
        Err(e) => {
            let _ = writeln!(err, "{}: auth aws: {e}", crate::PROGRAM);
            ExitCode::FAILURE
        }
    }
}

/// `auth aws`: [`run`] with the Keychain (or the profile) and the real CLI.
pub fn cli(
    region: &str,
    profile: Option<&str>,
    args: &[OsString],
    err: &mut dyn Write,
) -> ExitCode {
    let prepared = match profile {
        Some(p) => prepare_profile(&super::sso::SsoCli::default(), p, region, args),
        None => prepare(&super::store::keychain(), &super::sts::AwsCli, region, args),
    };
    run(prepared, err)
}
