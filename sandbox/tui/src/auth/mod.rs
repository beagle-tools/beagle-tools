//! Claude's credential inside the sandbox: a long-lived subscription token
//! from `claude setup-token`, kept in the macOS Keychain and handed to each
//! iteration's `claude -p` without touching a disk or a command line.
//!
//! ```text
//! claude setup-token ─(copy)─▶ beagle sandbox auth set-claude (stdin, no echo)
//!                                   │
//!                                   ▼
//!              Keychain  service beagle-sandbox.claude-oauth-token.v2
//!                                   │ load (never prompts)
//!                                   ▼
//! runner ── Command::env(CLAUDE_CODE_OAUTH_TOKEN, …) ──▶ podman exec --env CLAUDE_CODE_OAUTH_TOKEN …
//!            (value only in podman's environment)          (name only on the command line)
//! ```
//!
//! **Why `--env NAME` on `podman exec`.** Given a name without `=value`,
//! podman copies the value from its own environment, so `ps` shows only
//! the name. It is set per iteration on `exec`, not on `podman run`, so it
//! is not in the container's stored config (`podman inspect`) either.
//! `--secret` was the other candidate: it only works on `podman run`, and
//! podman's file driver keeps the value on the VM's disk; a token file on
//! a tmpfs would still sit where the agent can read it. Claude Code reads
//! the variable at start, and the token never lands in the run folder.
//!
//! The token is readable by the agent's own processes (the same user), as
//! any credential the agent uses must be; the proxy limits where it could
//! go.

pub mod keychain;

use std::io::{self, BufRead, Read, Write};
use std::process::{Command, ExitCode};

pub use keychain::{Keychain, NEEDS_APPROVAL};

/// The Keychain service the token is stored under.
pub const SERVICE: &str = "beagle-sandbox.claude-oauth-token.v2";

/// Where older builds kept it ([`Keychain`] moves it over).
pub const LEGACY_SERVICE: &str = "beagle-sandbox.claude-oauth-token";

/// The Keychain account under [`SERVICE`].
pub const ACCOUNT: &str = "beagle";

/// The variable Claude Code reads a `claude setup-token` token from.
pub const TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";

/// Longest input `set-claude` reads; a token is ~100 characters.
const MAX_INPUT: u64 = 4096;

/// Where the token is kept: the Keychain, or a map in tests.
pub trait SecretStore {
    /// The value of `account`, `None` when absent.
    ///
    /// # Errors
    /// The store's error, for a person.
    fn get(&self, account: &str) -> Result<Option<String>, String>;

    /// Stores `value` as `account`, replacing any old one.
    ///
    /// # Errors
    /// The store's error, for a person.
    fn set(&self, account: &str, value: &str) -> Result<(), String>;

    /// Removes `account`; `false` when it wasn't there.
    ///
    /// # Errors
    /// The store's error, for a person.
    fn delete(&self, account: &str) -> Result<bool, String>;
}

/// The Keychain store the token lives in.
#[must_use]
pub fn keychain() -> Keychain {
    Keychain::new(SERVICE, LEGACY_SERVICE)
}

/// Claude's token. It has no `Display`, and `Debug` hides it, so it can't
/// end up in a log line by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

impl Token {
    /// Checks `raw` is one token: a single line, no spaces, not an API key.
    ///
    /// # Errors
    /// What is wrong with it, never quoting it.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let lines: Vec<&str> = raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let token = match lines.as_slice() {
            [] => return Err("no token on stdin".to_owned()),
            [one] => *one,
            _ => {
                return Err(
                    "expected only the token on stdin, one line; got several lines".to_owned(),
                )
            }
        };
        if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("the token has spaces in it; paste just the token".to_owned());
        }
        if token.starts_with("sk-ant-api") {
            return Err(
                "that is an API key; the sandbox signs in with a `claude setup-token` token"
                    .to_owned(),
            );
        }
        if token.len() < 20 {
            return Err("that is too short to be a `claude setup-token` token".to_owned());
        }
        Ok(Self(token.to_owned()))
    }

    /// The token, for the runner's credential provider, which hands it to
    /// podman the same way [`Token::inject`] does.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    /// Adds `--env CLAUDE_CODE_OAUTH_TOKEN` to a `podman exec` being built
    /// and puts the value in that one process's environment, where podman
    /// reads it. Call it among the exec options, before the container name.
    pub fn inject(&self, podman_exec: &mut Command) {
        podman_exec
            .arg("--env")
            .arg(TOKEN_ENV)
            .env(TOKEN_ENV, &self.0);
    }
}

/// Stores `token`, replacing any old one. The old item is deleted first so
/// the running build of `beagle` owns the new one (as `beagle serve
/// secrets sync` does).
///
/// # Errors
/// The store's error.
pub fn store(store: &dyn SecretStore, token: &Token) -> Result<(), String> {
    store.delete(ACCOUNT)?;
    store.set(ACCOUNT, &token.0)
}

/// The stored token, for a run. A missing or unreadable token stops the
/// run as `blocked_auth`.
///
/// # Errors
/// Why there is no token, with what to run.
pub fn load(store: &dyn SecretStore) -> Result<Token, String> {
    match store.get(ACCOUNT)? {
        Some(value) => Token::parse(&value).map_err(|e| {
            format!("the stored Claude token is unusable ({e}); run `beagle sandbox auth set-claude`")
        }),
        None => Err(
            "no Claude token: run `claude setup-token`, then pipe the token into `beagle sandbox auth set-claude`"
                .to_owned(),
        ),
    }
}

/// Reads what `auth set-claude` was given: all of `input`, or only the
/// first line when a person is typing. At most 4 KiB.
///
/// # Errors
/// Reading failed.
pub fn read_input(input: &mut dyn BufRead, one_line: bool) -> io::Result<String> {
    let mut raw = String::new();
    let mut limited = input.take(MAX_INPUT);
    if one_line {
        limited.read_line(&mut raw)?;
    } else {
        limited.read_to_string(&mut raw)?;
    }
    Ok(raw)
}

/// `auth set-claude`: checks and stores the token in `raw`. Prints only
/// whether that worked.
pub fn set_claude(
    store: &dyn SecretStore,
    raw: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let stored = Token::parse(raw).and_then(|token| self::store(store, &token));
    match stored {
        Ok(()) => {
            let _ = writeln!(
                out,
                "stored the Claude token in the Keychain ({SERVICE}); `beagle sandbox auth status` checks it"
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{}: auth set-claude: {e}", crate::PROGRAM);
            ExitCode::FAILURE
        }
    }
}

/// `auth status`: whether a usable token is stored. Never prints it.
pub fn status(store: &dyn SecretStore, out: &mut dyn Write) -> ExitCode {
    match load(store) {
        Ok(_) => {
            let _ = writeln!(out, "claude: token stored in the Keychain ({SERVICE})");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(out, "claude: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `auth status`: every credential the sandbox uses, one line each (Claude,
/// the GitHub App, AWS), then whether the AWS CLI v2 is there (SSO mode
/// needs it); fails when a credential is missing. Never prints a value.
pub fn status_all(out: &mut dyn Write) -> ExitCode {
    let codes = [
        status(&keychain(), out),
        crate::github::status(&crate::github::keychain(), out),
        crate::aws::store::status(&crate::aws::store::keychain(), out),
        mapping_status(out),
    ];
    // Informational: only plans with an `AWS:` line need the CLI.
    let _ = writeln!(
        out,
        "{}",
        crate::aws::sso::cli_line(crate::aws::sso::cli_version()).1
    );
    if codes.iter().all(|c| *c == ExitCode::SUCCESS) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `auth status`'s lines on the GitHub account mapping; fails when the
/// file doesn't read (every plan without `as` would stop).
fn mapping_status(out: &mut dyn Write) -> ExitCode {
    let lines = crate::plan::account::mapping_status(&crate::github::keychain());
    for (_, _, text) in &lines {
        let _ = writeln!(out, "{text}");
    }
    if lines.iter().any(|(good, required, _)| !good && *required) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// One `doctor` line: whether it is fine, whether a run needs it, and the
/// text.
pub(crate) type DoctorLine = (bool, bool, String);

/// `doctor`'s credential lines, from the three stores: Claude's token and
/// the GitHub App are required, the AWS key is optional (only plans with an
/// `AWS:` line use it). Says where each is, never a value.
pub(crate) fn doctor_lines(
    claude: &dyn SecretStore,
    github: &dyn SecretStore,
    aws: &dyn SecretStore,
) -> Vec<DoctorLine> {
    let claude = match load(claude) {
        Ok(_) => (
            true,
            true,
            format!("claude: token stored in the Keychain ({SERVICE})"),
        ),
        Err(e) => (false, true, format!("claude: {e}")),
    };
    let github = match crate::github::logins::load(github) {
        Ok(l) if !l.list.is_empty() => (
            true,
            true,
            format!(
                "github: as user {} (`auth set-github-user`; the App is not used)",
                l.summary()
            ),
        ),
        Err(e) => (false, true, format!("github: {e}")),
        Ok(_) => match crate::github::load(github) {
            Ok(_) => (
                true,
                true,
                format!(
                    "github: App stored in the Keychain ({})",
                    crate::github::SERVICE
                ),
            ),
            Err(e) => (false, true, format!("github: {e}")),
        },
    };
    let aws = match crate::aws::store::load(aws) {
        Ok(_) => (
            true,
            false,
            format!(
                "aws: key stored in the Keychain ({})",
                crate::aws::store::SERVICE
            ),
        ),
        Err(e) => (
            false,
            false,
            format!("aws (optional, only plans with an `AWS:` line in ## May): {e}"),
        ),
    };
    vec![claude, github, aws]
}

/// Turns terminal echo off while it lives, when stdin is a terminal, so a
/// pasted token isn't shown. `stty` gets the terminal as its stdin and
/// nothing else; the token is never on its command line.
#[derive(Debug)]
pub(crate) struct NoEcho {
    active: bool,
}

impl NoEcho {
    pub(crate) fn new() -> Self {
        use std::io::IsTerminal;
        let active = io::stdin().is_terminal()
            && Command::new("stty")
                .arg("-echo")
                .status()
                .is_ok_and(|s| s.success());
        if active {
            eprint!("Paste the token from `claude setup-token` and press Enter (it won't show): ");
        }
        Self { active }
    }

    /// Whether a person is typing (read one line, not until end of input).
    pub(crate) fn interactive(&self) -> bool {
        self.active
    }
}

impl Drop for NoEcho {
    fn drop(&mut self) {
        if self.active {
            let _ = Command::new("stty").arg("echo").status();
            eprintln!();
        }
    }
}

#[cfg(test)]
mod tests;
