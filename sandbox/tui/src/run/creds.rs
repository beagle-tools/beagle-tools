//! The credentials a run hands to the container, behind one small trait so
//! each identity (Claude now; AWS and GitHub as they land) plugs in the
//! same way and tests use fakes.
//!
//! ```text
//! before each round ──▶ refresh(now, wall_left)  (Err ──▶ blocked_auth)
//! every podman exec ──▶ env()  ──▶ `--env NAME` args + values in podman's
//!                                  own environment (never on a command line)
//! ```

use std::ffi::OsString;
use std::time::Duration;

use time::OffsetDateTime;

use crate::auth::{self, SecretStore, Token};

/// One identity's credentials for a run.
pub(crate) trait Credential {
    /// A short name for logs and errors (`claude`, `aws`, `github`).
    fn name(&self) -> &'static str;

    /// Mints new credentials when the current ones would expire too soon
    /// for a round starting at `now`, sized to `wall_left` of the run.
    /// `Ok(true)` when it minted. An `Err` stops the run as `blocked_auth`.
    fn refresh(&mut self, now: OffsetDateTime, wall_left: Duration) -> Result<bool, String>;

    /// The variables every exec gets, `(name, value)`. Values are secrets:
    /// they go only into the podman process's environment.
    fn env(&self) -> Vec<(String, String)>;
}

/// Claude's subscription token from the Keychain. It doesn't expire
/// within a run, so `refresh` has nothing to do.
#[derive(Debug)]
pub(crate) struct Claude(Token);

impl Claude {
    /// Loads the stored token. `Err` says what to run.
    pub(crate) fn load(store: &dyn SecretStore) -> Result<Self, String> {
        auth::load(store).map(Self)
    }
}

impl Credential for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn refresh(&mut self, _: OffsetDateTime, _: Duration) -> Result<bool, String> {
        Ok(false)
    }

    fn env(&self) -> Vec<(String, String)> {
        vec![(auth::TOKEN_ENV.to_owned(), self.0.expose().to_owned())]
    }
}

/// Every provider's variables, in order.
pub(crate) fn env_of(creds: &[Box<dyn Credential + '_>]) -> Vec<(String, String)> {
    creds.iter().flat_map(|c| c.env()).collect()
}

/// `--env NAME` for each variable: the names only.
pub(crate) fn env_args(env: &[(String, String)]) -> Vec<OsString> {
    env.iter()
        .flat_map(|(name, _)| [OsString::from("--env"), OsString::from(name)])
        .collect()
}

/// Refreshes every provider; the first failure, named.
pub(crate) fn refresh_all(
    creds: &mut [Box<dyn Credential + '_>],
    now: OffsetDateTime,
    wall_left: Duration,
) -> Result<Vec<&'static str>, String> {
    let mut minted = Vec::new();
    for c in creds {
        if c.refresh(now, wall_left)
            .map_err(|e| format!("{}: {e}", c.name()))?
        {
            minted.push(c.name());
        }
    }
    Ok(minted)
}
