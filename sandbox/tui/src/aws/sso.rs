//! SSO mode: short-term keys from the Mac's current AWS login for one
//! named profile (`- AWS: … via profile <name>` in `## May`), instead of
//! the sandbox role (`sandbox/docs/aws-setup.md`, "SSO mode").
//!
//! ```text
//! host: aws configure export-credentials --profile <name> --format process
//!   (environment cleared; only the user's AWS config file and SSO cache
//!    are readable; no shared credentials file, no instance metadata)
//!     │ AccessKeyId, SecretAccessKey, SessionToken, Expiration
//!     ▼
//! SsoSession ── refresh_if_needed before each round (under 15 min left)
//!     │ not logged in / expired ──▶ Err ──▶ blocked_auth with
//!     │                                     `aws sso login --profile <name>`
//!     ▼
//! podman exec --env AWS_ACCESS_KEY_ID … (same path as the role's keys)
//! ```
//!
//! AWS can't down-scope these keys: the agent gets whatever the profile's
//! permission set allows. The proxy (only the plan's endpoints) and the
//! policy hook (no write verbs) still apply.

use std::ffi::OsString;
use std::process::Command;

use time::OffsetDateTime;

use super::sts::Credentials;

/// What to run when the profile's login is missing or expired.
#[must_use]
pub fn login_hint(profile: &str) -> String {
    format!("log in with `aws sso login --profile {profile}`, then try again")
}

/// Exports the current keys of a profile.
pub trait Export {
    /// The profile's current short-term keys.
    ///
    /// # Errors
    /// Not logged in, the login expired, or the CLI failed, for a person.
    fn export(&self, profile: &str) -> Result<Credentials, String>;
}

/// [`Export`] through the host's AWS CLI v2.
#[derive(Debug, Clone)]
pub struct SsoCli {
    program: OsString,
}

impl Default for SsoCli {
    fn default() -> Self {
        Self {
            program: "aws".into(),
        }
    }
}

impl SsoCli {
    /// Runs `program` instead of `aws` (tests use a fake script).
    #[must_use]
    pub fn with_program(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// `aws configure export-credentials --profile <profile> --format
    /// process`, with an environment holding only `PATH`, `HOME` (the SSO
    /// cache lives under it), the user's `AWS_CONFIG_FILE` when set, and
    /// settings that keep every other credential source out.
    #[must_use]
    pub fn command(&self, profile: &str) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.env_clear();
        for name in ["PATH", "HOME", "AWS_CONFIG_FILE"] {
            if let Some(v) = std::env::var_os(name) {
                cmd.env(name, v);
            }
        }
        cmd.env("AWS_SHARED_CREDENTIALS_FILE", "/dev/null")
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .env("AWS_PAGER", "")
            .args(["configure", "export-credentials", "--profile", profile])
            .args(["--format", "process"]);
        cmd
    }
}

impl Export for SsoCli {
    fn export(&self, profile: &str) -> Result<Credentials, String> {
        let out = self.command(profile).output().map_err(|e| {
            format!("profile {profile}: could not run `aws` (install the AWS CLI v2): {e}")
        })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stderr: String = stderr.trim().chars().take(400).collect();
            return Err(format!(
                "profile {profile}: not logged in or the login expired ({stderr})\n  {}",
                login_hint(profile)
            ));
        }
        let text = String::from_utf8(out.stdout).map_err(|_| "aws printed non-UTF-8".to_owned())?;
        parse_process_output(&text).map_err(|e| format!("profile {profile}: {e}"))
    }
}

/// The keys from `export-credentials --format process`. Long-term keys
/// (no session token or expiry) are refused: SSO mode passes only
/// short-term keys.
///
/// # Errors
/// A field is missing or the expiry isn't RFC 3339; never quotes a value.
pub fn parse_process_output(json: &str) -> Result<Credentials, String> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| format!("export-credentials printed bad JSON: {e}"))?;
    let field = |name: &str| {
        value
            .get(name)
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let (Some(token), Some(expiry)) = (field("SessionToken"), field("Expiration")) else {
        return Err(
            "the profile gives long-term keys (no session token or expiry); SSO mode passes only short-term keys, so use an SSO profile"
                .to_owned(),
        );
    };
    let expiration = OffsetDateTime::parse(&expiry, &time::format_description::well_known::Rfc3339)
        .map_err(|e| format!("export-credentials printed a bad Expiration: {e}"))?;
    Ok(Credentials {
        access_key_id: field("AccessKeyId").ok_or("export-credentials printed no AccessKeyId")?,
        secret_access_key: field("SecretAccessKey")
            .ok_or("export-credentials printed no SecretAccessKey")?,
        session_token: token,
        expiration,
    })
}

/// A run's keys from one profile.
#[derive(Debug)]
pub struct SsoSession {
    profile: String,
    /// The current keys.
    pub credentials: Credentials,
}

impl SsoSession {
    /// Exports the profile's keys. A failure stops the run as `blocked_auth`.
    ///
    /// # Errors
    /// Not logged in, expired, or already-expired keys.
    pub fn start(exp: &dyn Export, profile: &str, now: OffsetDateTime) -> Result<Self, String> {
        Ok(Self {
            profile: profile.to_owned(),
            credentials: fresh(exp, profile, now)?,
        })
    }

    /// Before a round: exports again when under [`super::sts::REFRESH_MARGIN`]
    /// is left (the CLI renews the role keys from the SSO login). `Ok(true)`
    /// when the keys changed.
    ///
    /// # Errors
    /// The login expired; the run stops as `blocked_auth`.
    pub fn refresh_if_needed(
        &mut self,
        exp: &dyn Export,
        now: OffsetDateTime,
    ) -> Result<bool, String> {
        if !self.credentials.needs_refresh(now) {
            return Ok(false);
        }
        let creds = fresh(exp, &self.profile, now)?;
        let changed = creds != self.credentials;
        self.credentials = creds;
        Ok(changed)
    }
}

/// Exported keys that haven't already expired.
fn fresh(exp: &dyn Export, profile: &str, now: OffsetDateTime) -> Result<Credentials, String> {
    let creds = exp.export(profile)?;
    if creds.expiration <= now {
        return Err(format!(
            "profile {profile}: the exported keys have expired\n  {}",
            login_hint(profile)
        ));
    }
    Ok(creds)
}

/// The `auth status`/`doctor` line for `aws --version`'s output: SSO mode
/// (and the role's setup) need the AWS CLI v2. `(ok, text)`.
#[must_use]
pub fn cli_line(version: Result<String, String>) -> (bool, String) {
    match version {
        Ok(v) if v.trim_start().starts_with("aws-cli/2.") => {
            let first = v.split_whitespace().next().unwrap_or_default();
            (true, format!("aws cli: {first}"))
        }
        Ok(v) => (
            false,
            format!(
                "aws cli: `{}` is not v2; SSO mode needs the AWS CLI v2 (`brew install awscli`)",
                v.split_whitespace().next().unwrap_or("?")
            ),
        ),
        Err(_) => (
            false,
            "aws cli: not found; plans with an `AWS:` line need the AWS CLI v2 (`brew install awscli`)"
                .to_owned(),
        ),
    }
}

/// `aws --version` on the host (v1 prints it on stderr).
///
/// # Errors
/// `aws` is missing or failed.
pub fn cli_version() -> Result<String, String> {
    let out = Command::new("aws")
        .arg("--version")
        .env("AWS_PAGER", "")
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("aws --version: {}", out.status));
    }
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(text)
}
