//! Minting and refreshing the sandbox's temporary AWS keys.
//!
//! [`Sts`] is the seam: [`AwsCli`] runs the AWS CLI on the host, tests use
//! a fake. **Why the CLI, not our own `SigV4`:** `aws` is already needed to
//! deploy the role and create the key (`sandbox/docs/aws-setup.md`), it
//! handles regional endpoints, retries and clock skew, and signing code we
//! write is code we'd have to get right forever. One process start per
//! hour costs nothing. The secret reaches it through its environment, never
//! its arguments, and the environment is cleared first and points every
//! profile file at `/dev/null`, so no profile, SSO session or other
//! account on the Mac can be picked up by mistake.
//!
//! [`Session`] holds a run's keys and refreshes them before an iteration
//! that would start with under [`REFRESH_MARGIN`] left (task 13 calls
//! [`Session::refresh_if_needed`]).

use std::ffi::OsString;
use std::process::Command;
use std::time::Duration;

use time::OffsetDateTime;

use super::plan::Access;
use super::store::UserKey;
use super::{IAM_PATH, ROLE_NAME, S3_OBJECTS_TAG, SESSION_PREFIX};

/// Longest session the role allows (its `MaxSessionDuration`).
pub const MAX_SESSION: Duration = Duration::from_hours(1);

/// Shortest session STS issues.
pub const MIN_SESSION: Duration = Duration::from_mins(15);

/// Refresh when fewer than this many seconds are left.
pub const REFRESH_MARGIN: Duration = Duration::from_mins(15);

/// Temporary keys for the role. `Debug` hides the secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub(crate) access_key_id: String,
    pub(crate) secret_access_key: String,
    pub(crate) session_token: String,
    /// When they stop working.
    pub expiration: OffsetDateTime,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Credentials(<redacted>, expires {})", self.expiration)
    }
}

impl Credentials {
    /// Adds `--env AWS_ACCESS_KEY_ID` (and the secret and session token) to
    /// a `podman exec` being built, with the values only in that process's
    /// environment, as `auth` does for Claude's token. Call it among the
    /// exec options, before the container name.
    pub fn inject(&self, podman_exec: &mut Command) {
        for (name, value) in [
            ("AWS_ACCESS_KEY_ID", &self.access_key_id),
            ("AWS_SECRET_ACCESS_KEY", &self.secret_access_key),
            ("AWS_SESSION_TOKEN", &self.session_token),
        ] {
            podman_exec.arg("--env").arg(name).env(name, value);
        }
    }

    /// Whether they should be replaced before an iteration starts at `now`.
    #[must_use]
    pub fn needs_refresh(&self, now: OffsetDateTime) -> bool {
        self.expiration - now < REFRESH_MARGIN
    }
}

/// One `sts assume-role` call. Nothing in it is secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssumeCall {
    /// `arn:<partition>:iam::<account>:role/beagle-sandbox/beagle-sandbox-readonly`.
    pub role_arn: String,
    /// `sandbox-<id>`.
    pub session_name: String,
    /// 900–3600.
    pub duration_secs: u64,
    /// Session tags: only the S3 object opt-in, when the plan asks.
    pub tags: Vec<(String, String)>,
    /// The region whose STS endpoint is called.
    pub region: String,
}

/// Talks to STS with the assumer user's key.
pub trait Sts {
    /// The ARN of the key's IAM user (`sts get-caller-identity`).
    ///
    /// # Errors
    /// The call failed, for a person.
    fn caller_arn(&self, key: &UserKey, region: &str) -> Result<String, String>;

    /// Assumes the role.
    ///
    /// # Errors
    /// The call failed, for a person.
    fn assume_role(&self, key: &UserKey, call: &AssumeCall) -> Result<Credentials, String>;
}

/// The role's ARN in the same account and partition as the user `user_arn`
/// (`arn:aws:iam::<account>:user/beagle-sandbox/beagle-sandbox-assumer`),
/// so no account ID is ever configured or committed.
///
/// # Errors
/// `user_arn` isn't an IAM user ARN.
pub fn role_arn(user_arn: &str) -> Result<String, String> {
    let parts: Vec<&str> = user_arn.splitn(6, ':').collect();
    match parts.as_slice() {
        ["arn", partition, "iam", "", account, resource]
            if resource.starts_with("user/")
                && account.len() == 12
                && account.chars().all(|c| c.is_ascii_digit()) =>
        {
            Ok(format!(
                "arn:{partition}:iam::{account}:role{IAM_PATH}{ROLE_NAME}"
            ))
        }
        _ => Err("the stored AWS key is not an IAM user's key".to_owned()),
    }
}

/// The session length for a run with `wall_left` to go: at most an hour,
/// at least STS's 15 minutes.
#[must_use]
pub fn duration_for(wall_left: Duration) -> Duration {
    wall_left.clamp(MIN_SESSION, MAX_SESSION)
}

/// The call for sandbox `id`.
#[must_use]
pub fn call_for(role_arn: String, id: &str, access: &Access, wall_left: Duration) -> AssumeCall {
    let tags = if access.s3_objects {
        vec![(S3_OBJECTS_TAG.0.to_owned(), S3_OBJECTS_TAG.1.to_owned())]
    } else {
        Vec::new()
    };
    AssumeCall {
        role_arn,
        session_name: format!("{SESSION_PREFIX}{id}"),
        duration_secs: duration_for(wall_left).as_secs(),
        tags,
        region: access.default_region().to_owned(),
    }
}

/// A run's AWS keys and what is needed to mint them again.
#[derive(Debug)]
pub struct Session {
    call: AssumeCall,
    /// The current keys.
    pub credentials: Credentials,
}

impl Session {
    /// Assumes the role for sandbox `id`. A failure stops the run as
    /// `blocked_auth`.
    ///
    /// # Errors
    /// STS refused or couldn't be reached, for a person.
    pub fn start(
        sts: &dyn Sts,
        key: &UserKey,
        id: &str,
        access: &Access,
        wall_left: Duration,
    ) -> Result<Self, String> {
        let user = sts.caller_arn(key, access.default_region())?;
        let call = call_for(role_arn(&user)?, id, access, wall_left);
        let credentials = sts.assume_role(key, &call)?;
        Ok(Self { call, credentials })
    }

    /// Before an iteration: mints new keys when fewer than
    /// [`REFRESH_MARGIN`] are left, sized to `wall_left`. `Ok(true)` when
    /// it did.
    ///
    /// # Errors
    /// STS refused; the run stops as `blocked_auth`.
    pub fn refresh_if_needed(
        &mut self,
        sts: &dyn Sts,
        key: &UserKey,
        now: OffsetDateTime,
        wall_left: Duration,
    ) -> Result<bool, String> {
        if !self.credentials.needs_refresh(now) {
            return Ok(false);
        }
        self.call.duration_secs = duration_for(wall_left).as_secs();
        self.credentials = sts.assume_role(key, &self.call)?;
        Ok(true)
    }
}

/// [`Sts`] through the host's `aws` binary.
#[derive(Debug, Clone, Default)]
pub struct AwsCli;

impl AwsCli {
    /// `aws <args>` with only the key in its environment.
    #[must_use]
    pub fn command(key: &UserKey, region: &str, args: &[OsString]) -> Command {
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
            .env("AWS_ACCESS_KEY_ID", &key.id)
            .env("AWS_SECRET_ACCESS_KEY", &key.secret)
            .args(args)
            .args([
                "--output",
                "json",
                "--cli-connect-timeout",
                "10",
                "--cli-read-timeout",
                "30",
            ]);
        cmd
    }

    /// The arguments of `aws sts assume-role` for `call`.
    #[must_use]
    pub fn assume_args(call: &AssumeCall) -> Vec<OsString> {
        let mut args: Vec<OsString> = [
            "sts",
            "assume-role",
            "--role-arn",
            &call.role_arn,
            "--role-session-name",
            &call.session_name,
            "--duration-seconds",
            &call.duration_secs.to_string(),
        ]
        .iter()
        .map(OsString::from)
        .collect();
        for (k, v) in &call.tags {
            args.push("--tags".into());
            args.push(format!("Key={k},Value={v}").into());
        }
        args
    }

    fn run(cmd: &mut Command) -> Result<String, String> {
        let out = cmd
            .output()
            .map_err(|e| format!("could not run `aws` (install the AWS CLI v2): {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stderr: String = stderr.trim().chars().take(400).collect();
            return Err(format!("aws {}: {stderr}", out.status));
        }
        String::from_utf8(out.stdout).map_err(|_| "aws printed non-UTF-8".to_owned())
    }
}

impl Sts for AwsCli {
    fn caller_arn(&self, key: &UserKey, region: &str) -> Result<String, String> {
        let args = ["sts", "get-caller-identity"].map(OsString::from);
        let json = Self::run(&mut Self::command(key, region, &args))?;
        let value: serde_json::Value =
            serde_json::from_str(&json).map_err(|e| format!("get-caller-identity: {e}"))?;
        value
            .get("Arn")
            .and_then(|a| a.as_str())
            .map(str::to_owned)
            .ok_or_else(|| "get-caller-identity printed no Arn".to_owned())
    }

    fn assume_role(&self, key: &UserKey, call: &AssumeCall) -> Result<Credentials, String> {
        let args = Self::assume_args(call);
        parse_assume_output(&Self::run(&mut Self::command(key, &call.region, &args))?)
    }
}

/// The keys from `aws sts assume-role --output json`.
///
/// # Errors
/// A field is missing or the expiry isn't RFC 3339.
pub fn parse_assume_output(json: &str) -> Result<Credentials, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("assume-role printed bad JSON: {e}"))?;
    let creds = value
        .get("Credentials")
        .ok_or("assume-role printed no Credentials")?;
    let field = |name: &str| {
        creds
            .get(name)
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| format!("assume-role printed no {name}"))
    };
    let expiration = OffsetDateTime::parse(
        &field("Expiration")?,
        &time::format_description::well_known::Rfc3339,
    )
    .map_err(|e| format!("assume-role printed a bad Expiration: {e}"))?;
    Ok(Credentials {
        access_key_id: field("AccessKeyId")?,
        secret_access_key: field("SecretAccessKey")?,
        session_token: field("SessionToken")?,
        expiration,
    })
}
