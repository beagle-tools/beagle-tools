//! What `git` and `gh` inside the container need, as environment variables
//! only: the token is never written to `.git/config`, a credentials file
//! or anywhere else on disk.
//!
//! ```text
//! gh   ── GH_TOKEN
//! git  ── GIT_CONFIG_COUNT/KEY_n/VALUE_n (command-line scope, wins over every file):
//!           credential.https://github.com.helper = ""     (drop any other helper)
//!           credential.https://github.com.helper = !f() { … echo "password=$GH_TOKEN"; }; f
//!      ── GIT_AUTHOR_* / GIT_COMMITTER_* = <slug>[bot] <id+slug[bot]@users.noreply.github.com>
//!                                          (user mode: <name> <public email, else id+login@users.noreply.github.com>;
//!                                           a plan's `author` replaces both, [`with_author`])
//! ```
//!
//! [`apply`] puts them on a `podman exec` as `--env NAME` (name only) and
//! the values in podman's own environment, so `ps` shows no token and it
//! is not in the container's stored config.

use std::process::Command;

use super::user::UserGrant;
use super::{Grant, Identity};

/// The credential helper: answers `get` with the token from the
/// environment, ignores `store` and `erase`.
pub const CREDENTIAL_HELPER: &str = r#"!f() { test "$1" = get || exit 0; echo username=x-access-token; echo "password=${GH_TOKEN:?}"; }; f"#;

/// The git config key the helper is set under.
const HELPER_KEY: &str = "credential.https://github.com.helper";

/// The variables for one iteration, in a stable order. Only `GH_TOKEN`
/// is secret.
#[must_use]
pub fn vars(grant: &Grant) -> Vec<(&'static str, String)> {
    let mut vars = vec![("GH_TOKEN", grant.token.secret.0.clone())];
    vars.extend(public_vars(&grant.identity));
    vars
}

/// User mode: the same variables, with the user's token and their
/// GitHub noreply identity.
#[must_use]
pub fn user_vars(grant: &UserGrant) -> Vec<(&'static str, String)> {
    let mut vars = vec![("GH_TOKEN", grant.token.0.clone())];
    vars.extend(git_vars(grant.name.clone(), grant.email()));
    vars
}

/// Everything but the token.
#[must_use]
pub fn public_vars(identity: &Identity) -> Vec<(&'static str, String)> {
    git_vars(identity.name(), identity.email())
}

/// The prompts off, git's env-only helper, and who commits.
fn git_vars(name: String, email: String) -> Vec<(&'static str, String)> {
    vec![
        ("GH_PROMPT_DISABLED", "1".to_owned()),
        ("GIT_TERMINAL_PROMPT", "0".to_owned()),
        ("GIT_CONFIG_COUNT", "2".to_owned()),
        ("GIT_CONFIG_KEY_0", HELPER_KEY.to_owned()),
        ("GIT_CONFIG_VALUE_0", String::new()),
        ("GIT_CONFIG_KEY_1", HELPER_KEY.to_owned()),
        ("GIT_CONFIG_VALUE_1", CREDENTIAL_HELPER.to_owned()),
        ("GIT_AUTHOR_NAME", name.clone()),
        ("GIT_AUTHOR_EMAIL", email.clone()),
        ("GIT_COMMITTER_NAME", name),
        ("GIT_COMMITTER_EMAIL", email),
    ]
}

/// `vars` with the author and committer set to `name <email>`: a plan's
/// `author = "Name <email>"`.
#[must_use]
pub fn with_author(
    mut vars: Vec<(&'static str, String)>,
    name: &str,
    email: &str,
) -> Vec<(&'static str, String)> {
    for (k, v) in &mut vars {
        match *k {
            "GIT_AUTHOR_NAME" | "GIT_COMMITTER_NAME" => name.clone_into(v),
            "GIT_AUTHOR_EMAIL" | "GIT_COMMITTER_EMAIL" => email.clone_into(v),
            _ => {}
        }
    }
    vars
}

/// Adds `--env NAME` for each variable to `exec` (a `podman exec` being
/// built, before the container name) and sets the values in its
/// environment, where podman copies them from.
pub fn apply(exec: &mut Command, vars: &[(&'static str, String)]) {
    for (name, value) in vars {
        exec.arg("--env").arg(name).env(name, value);
    }
}
