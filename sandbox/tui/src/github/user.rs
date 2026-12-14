//! User mode: the sandbox's `git` and `gh` run as the user's own GitHub
//! login, taken from the host's `gh` for that one named login, instead of
//! the GitHub App. Commits and PRs show as that user. Nothing but the
//! policy hook and the repo's rulesets stand between the agent and what
//! that login can do, so the login is never guessed:
//!
//! ```text
//! auth set-github-user <login>  ─▶ Keychain beagle-sandbox.github.v2 / user-logins
//!                                   (an allow-list; the plan's `as <login>` or the
//!                                    default picks one, see [`super::logins`])
//! each round:   login still on the list? (else refused)
//!   gh auth token --hostname github.com --user <login>   (never the active account;
//!        │                                                 GH_TOKEN etc. cleared first)
//!        ▼
//!   GH_TOKEN=<token> gh api user ─▶ login must be <login> (else refused)
//!        │                           public email, else
//!        │                           id ─▶ <id>+<login>@users.noreply.github.com
//!        ▼
//!   env::user_vars ─▶ GH_TOKEN + git's env-only helper + GIT_AUTHOR_*/GIT_COMMITTER_*
//! ```

use std::io::Write;
use std::process::{Command, ExitCode};

use serde::Deserialize;

use super::logins::{self, Logins};
use super::{Secret, SecretStore, SERVICE};

/// The Keychain account (under [`SERVICE`]) that held the one login
/// before the list ([`logins::USER_LOGINS`]); read once and migrated.
pub const USER_LOGIN: &str = "user-login";

/// Variables that would make `gh` use a token other than the login's.
const TOKEN_VARS: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GH_HOST",
];

/// Whether `s` can be a GitHub login: 1–39 letters, digits or single
/// hyphens, not starting or ending with one.
#[must_use]
pub fn valid_login(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 39
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Runs `gh`. Tests use a fake.
pub trait Gh {
    /// `gh <args>`; with `token`, as `GH_TOKEN`. Stdout on success, a
    /// short reason otherwise. Never says the token.
    ///
    /// # Errors
    /// When gh can't start or exits non-zero.
    fn run(&self, args: &[&str], token: Option<&Secret>) -> Result<String, String>;
}

/// The host's `gh`, with every token variable cleared so only the named
/// login's stored token (or the one given) is used.
#[derive(Debug, Clone, Copy, Default)]
pub struct GhCli;

impl Gh for GhCli {
    fn run(&self, args: &[&str], token: Option<&Secret>) -> Result<String, String> {
        let out = command(args, token)
            .output()
            .map_err(|e| format!("can't run gh ({e}); install the GitHub CLI"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.lines().next().unwrap_or("").trim();
        Err(format!("`gh {}` failed: {said}", args.join(" ")))
    }
}

/// `gh <args>` with every token variable cleared, then `GH_TOKEN` set
/// when `token` is given.
pub(crate) fn command(args: &[&str], token: Option<&Secret>) -> Command {
    let mut cmd = Command::new("gh");
    cmd.args(args).env("GH_PROMPT_DISABLED", "1");
    for var in TOKEN_VARS {
        cmd.env_remove(var);
    }
    if let Some(t) = token {
        cmd.env("GH_TOKEN", &t.0);
    }
    cmd
}

/// The user's token and who GitHub says it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserGrant {
    /// The token from `gh auth token --user <login>`.
    pub token: Secret,
    /// The login, as GitHub spells it.
    pub login: String,
    /// The account's numeric id, for the noreply email.
    pub id: u64,
    /// The profile name, or the login when it has none.
    pub name: String,
    /// The profile's public email, when it shows one.
    pub public_email: Option<String>,
}

impl UserGrant {
    /// Who commits are by: the profile's public email, else the
    /// account's GitHub noreply address; both link commits to it.
    #[must_use]
    pub fn email(&self) -> String {
        self.public_email
            .clone()
            .unwrap_or_else(|| format!("{}+{}@users.noreply.github.com", self.id, self.login))
    }
}

/// A public email fit for `GIT_AUTHOR_EMAIL`: one `@`, no spaces or
/// control characters.
fn plain_email(e: &str) -> bool {
    e.len() <= 254
        && e.split_once('@')
            .is_some_and(|(u, h)| !u.is_empty() && !h.is_empty() && !h.contains('@'))
        && !e
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>'))
}

#[derive(Deserialize)]
struct ApiUser {
    login: String,
    id: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

/// The stored token for `login` in the host's gh, never the active one.
fn token_for(gh: &dyn Gh, login: &str) -> Result<Secret, String> {
    if !valid_login(login) {
        return Err(format!("`{login}` is not a GitHub login"));
    }
    let raw = gh
        .run(
            &["auth", "token", "--hostname", "github.com", "--user", login],
            None,
        )
        .map_err(|e| {
            format!("{e}\n  gh has no token for {login}: run `gh auth login` and add that account")
        })?;
    let token = raw.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err(format!("gh gave no usable token for {login}"));
    }
    Ok(Secret(token.to_owned()))
}

/// Checks the token is `login`'s with `gh api user`.
fn verify(gh: &dyn Gh, login: &str, token: Secret) -> Result<UserGrant, String> {
    let body = gh.run(&["api", "user"], Some(&token))?;
    let user: ApiUser = serde_json::from_str(&body)
        .map_err(|e| format!("`gh api user` gave something unexpected: {e}"))?;
    if !user.login.eq_ignore_ascii_case(login) {
        return Err(format!(
            "the token gh holds for {login} belongs to {}; refusing to use it",
            user.login
        ));
    }
    if !valid_login(&user.login) || user.id == 0 {
        return Err("`gh api user` gave an invalid login or id".to_owned());
    }
    let name = user
        .name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty() && !n.chars().any(char::is_control))
        .unwrap_or_else(|| user.login.clone());
    let public_email = user
        .email
        .map(|e| e.trim().to_owned())
        .filter(|e| plain_email(e));
    Ok(UserGrant {
        token,
        login: user.login,
        id: user.id,
        name,
        public_email,
    })
}

/// Fetches and checks `login`'s token; one shot.
///
/// # Errors
/// When gh has no token for it, or the token is someone else's.
pub fn grant(gh: &dyn Gh, login: &str) -> Result<UserGrant, String> {
    verify(gh, login, token_for(gh, login)?)
}

/// Keeps a run's grant current: re-reads the token every round and checks
/// it again with GitHub only when it changed.
pub struct UserMinter<'a> {
    gh: &'a dyn Gh,
    login: String,
    grant: Option<UserGrant>,
}

impl std::fmt::Debug for UserMinter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserMinter")
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

impl<'a> UserMinter<'a> {
    /// A minter for `login` (from [`logins::for_plan`]).
    #[must_use]
    pub fn new(gh: &'a dyn Gh, login: &str) -> Self {
        Self {
            gh,
            login: login.to_owned(),
            grant: None,
        }
    }

    /// The configured login.
    #[must_use]
    pub fn login(&self) -> &str {
        &self.login
    }

    /// The current grant.
    ///
    /// # Errors
    /// As [`grant`]; a run stops `blocked_auth`.
    pub fn current(&mut self) -> Result<&UserGrant, String> {
        let token = token_for(self.gh, &self.login)?;
        let fresh = match self.grant.take() {
            Some(g) if g.token == token => g,
            _ => verify(self.gh, &self.login, token)?,
        };
        Ok(self.grant.insert(fresh))
    }
}

/// What reading the stored logins says when the Keychain wants approval
/// for this build.
pub const NEEDS_APPROVAL: &str = "the Keychain wants approval for this build of beagle; store the login again with `beagle sandbox auth set-github-user <login>`";

/// What `auth set-github-user` does to the stored list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserChange {
    /// `<login> [--default]`: check it and add it (the first one added, or
    /// with `--default`, becomes the default).
    Add {
        /// The login.
        login: String,
        /// `--default`.
        default: bool,
    },
    /// `--remove <login>`.
    Remove(String),
    /// `--clear`: forget every login, so runs go back to the App.
    Clear,
}

/// `auth set-github-user`: edits the allow-list of logins. Adding checks
/// gh holds that login's token and that GitHub agrees before storing it.
pub fn set_user(
    store: &dyn SecretStore,
    gh: &dyn Gh,
    change: &UserChange,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    match apply(store, gh, change) {
        Ok(line) => {
            let _ = writeln!(out, "{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "{}: auth set-github-user: {e}", crate::PROGRAM);
            ExitCode::FAILURE
        }
    }
}

/// [`set_user`]'s work; the line to print.
fn apply(store: &dyn SecretStore, gh: &dyn Gh, change: &UserChange) -> Result<String, String> {
    let mut list = logins::load(store).or_else(|e| {
        // --clear must work even when what is stored can't be read.
        if *change == UserChange::Clear {
            Ok(Logins::default())
        } else {
            Err(e)
        }
    })?;
    let line = match change {
        UserChange::Add { login, default } => {
            let g = grant(gh, login)?;
            list.add(&g.login, *default)?;
            format!(
                "stored GitHub login {} ({SERVICE}): sandbox commits and PRs as it will be by {} <{}>",
                g.login,
                g.name,
                g.email()
            )
        }
        UserChange::Remove(login) => {
            list.remove(login)?;
            format!("removed GitHub login {login}")
        }
        UserChange::Clear => {
            list = Logins::default();
            "cleared every GitHub login: runs use the GitHub App when one is stored".to_owned()
        }
    };
    logins::save(store, &list)?;
    Ok(format!("{line}\nlogins: {}", list.summary()))
}
