//! The assumer user's access key: parsed from what `auth set-aws` is piped,
//! kept in the Keychain, loaded by the runner. Values are never printed.

use std::io::{self, IsTerminal, Read, Write};
use std::process::ExitCode;

use super::ASSUMER_USER;
use crate::auth::{Keychain, SecretStore, NEEDS_APPROVAL};

/// The Keychain service the key is stored under.
pub const SERVICE: &str = "beagle-sandbox.aws-assumer-key.v2";

/// Where older builds kept it ([`crate::auth::Keychain`] moves it
/// over).
pub const LEGACY_SERVICE: &str = "beagle-sandbox.aws-assumer-key";

/// The Keychain account under [`SERVICE`].
pub const ACCOUNT: &str = "beagle";

/// The Keychain store the key lives in.
#[must_use]
pub fn keychain() -> Keychain {
    Keychain::new(SERVICE, LEGACY_SERVICE)
}

/// The assumer user's long-lived key. No `Display`; `Debug` hides the
/// secret, so it can't reach a log line by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct UserKey {
    /// `AKIA…`; not secret on its own, but kept out of output anyway.
    pub(crate) id: String,
    pub(crate) secret: String,
}

impl std::fmt::Debug for UserKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UserKey(<redacted>)")
    }
}

impl UserKey {
    /// Reads the key from `raw`: the JSON `aws iam create-access-key`
    /// prints, or the key id and secret separated by whitespace.
    ///
    /// # Errors
    /// What is wrong, never quoting a value.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("no key on stdin".to_owned());
        }
        let (id, secret) = if raw.starts_with('{') {
            from_json(raw)?
        } else {
            match raw.split_whitespace().collect::<Vec<_>>().as_slice() {
                [id, secret] => ((*id).to_owned(), (*secret).to_owned()),
                _ => return Err(
                    "expected the JSON from `aws iam create-access-key`, or `<key id> <secret>`"
                        .to_owned(),
                ),
            }
        };
        if id.starts_with("ASIA") {
            return Err(
                "that is a temporary key (ASIA…); store the assumer user's long-lived key (AKIA…)"
                    .to_owned(),
            );
        }
        if !(id.len() == 20
            && id.starts_with("AKIA")
            && id
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        {
            return Err("the key id is not an access key id (AKIA + 16 characters)".to_owned());
        }
        if secret.len() != 40
            || !secret
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '+')
        {
            return Err("the secret is not an AWS secret access key (40 characters)".to_owned());
        }
        Ok(Self { id, secret })
    }

    fn to_stored(&self) -> String {
        serde_json::json!({ "AccessKeyId": self.id, "SecretAccessKey": self.secret }).to_string()
    }
}

/// `(id, secret)` from `create-access-key` JSON (or the stored form),
/// refusing a key that belongs to any user but the assumer.
fn from_json(raw: &str) -> Result<(String, String), String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| "stdin is not valid JSON".to_owned())?;
    let key = value.get("AccessKey").unwrap_or(&value);
    if let Some(user) = key.get("UserName").and_then(|u| u.as_str()) {
        if user != ASSUMER_USER {
            return Err(format!(
                "that key belongs to IAM user `{user}`; set-aws takes only `{ASSUMER_USER}`'s key"
            ));
        }
    }
    let field = |name: &str| {
        key.get(name)
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| format!("the JSON has no {name}"))
    };
    Ok((field("AccessKeyId")?, field("SecretAccessKey")?))
}

/// Stores `key`, replacing any old item.
///
/// # Errors
/// The store's error.
pub fn store(store: &dyn SecretStore, key: &UserKey) -> Result<(), String> {
    store.delete(ACCOUNT)?;
    store.set(ACCOUNT, &key.to_stored())
}

/// The stored key, for a run. Missing or unreadable is `blocked_auth`.
///
/// # Errors
/// Why there is no key, with what to run.
pub fn load(store: &dyn SecretStore) -> Result<UserKey, String> {
    let stored = store.get(ACCOUNT).map_err(|e| {
        if e == NEEDS_APPROVAL {
            "the Keychain wants approval for this build of beagle; store the AWS key again with `beagle sandbox auth set-aws`".to_owned()
        } else {
            e
        }
    })?;
    match stored {
        Some(value) => UserKey::parse(&value).map_err(|e| {
            format!("the stored AWS key is unusable ({e}); run `beagle sandbox auth set-aws` again")
        }),
        None => Err(
            "no AWS key: follow sandbox/docs/aws-setup.md, which pipes it into `beagle sandbox auth set-aws`"
                .to_owned(),
        ),
    }
}

/// `auth set-aws`: checks and stores the key in `raw`; prints only whether
/// that worked.
pub fn set_aws(
    store: &dyn SecretStore,
    raw: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    match UserKey::parse(raw).and_then(|key| self::store(store, &key)) {
        Ok(()) => {
            let _ = writeln!(
                out,
                "stored the {ASSUMER_USER} key in the Keychain ({SERVICE}); `beagle sandbox auth status` checks it"
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{}: auth set-aws: {e}", crate::PROGRAM);
            ExitCode::FAILURE
        }
    }
}

/// `auth set-aws` from stdin, which must be a pipe so the key never shows
/// on screen.
pub fn set_aws_stdin(out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        let _ = writeln!(
            err,
            "{}: auth set-aws: pipe the key in: `aws iam create-access-key --user-name {ASSUMER_USER} --profile <your-personal-profile> | beagle sandbox auth set-aws` (sandbox/docs/aws-setup.md)",
            crate::PROGRAM
        );
        return ExitCode::from(2);
    }
    let mut raw = String::new();
    if let Err(e) = stdin.lock().take(16 * 1024).read_to_string(&mut raw) {
        let _ = writeln!(err, "{}: auth set-aws: read stdin: {e}", crate::PROGRAM);
        return ExitCode::FAILURE;
    }
    set_aws(&keychain(), &raw, out, err)
}

/// The `aws` line of `auth status`; never prints the key.
pub fn status(store: &dyn SecretStore, out: &mut dyn Write) -> ExitCode {
    match load(store) {
        Ok(_) => {
            let _ = writeln!(
                out,
                "aws: {ASSUMER_USER} key stored in the Keychain ({SERVICE}); plans with an `AWS:` line in ## May get 1-hour read-only keys"
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(out, "aws: {e}");
            ExitCode::FAILURE
        }
    }
}
