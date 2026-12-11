//! User mode: the sandbox's `git` and `gh` run as the user's own GitHub
//! login, taken from the host's `gh` for that one named login, instead of
//! the GitHub App. Commits and PRs show as that user. Nothing but the
//! policy hook and the repo's rulesets stand between the agent and what
//! that login can do, so the login is never guessed:
//!
//! ```text
//! auth set-github-user <login>  ─▶ Keychain beagle-sandbox.github.v2 / user-login
//!
//! each round:
//!   gh auth token --hostname github.com --user <login>   (never the active account;
//!        │                                                 GH_TOKEN etc. cleared first)
//!        ▼
//!   GH_TOKEN=<token> gh api user ─▶ login must be <login> (else refused)
//!        │                           id ─▶ <id>+<login>@users.noreply.github.com
//!        ▼
//!   env::user_vars ─▶ GH_TOKEN + git's env-only helper + GIT_AUTHOR_*/GIT_COMMITTER_*
//! ```

use std::io::Write;
use std::process::{Command, ExitCode};

use serde::Deserialize;

use super::{Secret, SecretStore, SERVICE};

/// The Keychain account (under [`SERVICE`]) holding the login.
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
}

impl UserGrant {
    /// The account's GitHub noreply address, which links commits to it.
    #[must_use]
    pub fn email(&self) -> String {
        format!("{}+{}@users.noreply.github.com", self.id, self.login)
    }
}

#[derive(Deserialize)]
struct ApiUser {
    login: String,
    id: u64,
    #[serde(default)]
    name: Option<String>,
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
    Ok(UserGrant {
        token,
        login: user.login,
        id: user.id,
        name,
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
    /// A minter for `login` (from [`stored_login`]).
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

/// What reading the stored login says when the Keychain wants approval
/// for this build.
pub const NEEDS_APPROVAL: &str = "the Keychain wants approval for this build of beagle; store the login again with `beagle sandbox auth set-github-user <login>`";

/// The login set with `auth set-github-user`, if any.
///
/// # Errors
/// When the store can't be read or holds something that isn't a login.
pub fn stored_login(store: &dyn SecretStore) -> Result<Option<String>, String> {
    let stored = store.get(USER_LOGIN).map_err(|e| {
        if e == crate::auth::NEEDS_APPROVAL {
            NEEDS_APPROVAL.to_owned()
        } else {
            e
        }
    })?;
    match stored {
        None => Ok(None),
        Some(v) if valid_login(v.trim()) => Ok(Some(v.trim().to_owned())),
        Some(_) => Err(
            "the stored GitHub login is invalid; set it again with `beagle sandbox auth set-github-user <login>`"
                .to_owned(),
        ),
    }
}

/// `auth set-github-user <login>`: checks gh holds that login's token and
/// that GitHub agrees, then stores the login. `--clear` (`login = None`)
/// removes it, so runs go back to the App.
pub fn set_user(
    store: &dyn SecretStore,
    gh: &dyn Gh,
    login: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let result = match login {
        None => store.delete(USER_LOGIN).map(|_| {
            "cleared the GitHub login: runs use the GitHub App when one is stored".to_owned()
        }),
        Some(login) => grant(gh, login).and_then(|g| {
            store.delete(USER_LOGIN)?;
            store.set(USER_LOGIN, &g.login)?;
            Ok(format!(
                "stored GitHub login {} ({SERVICE}): sandbox commits and PRs will be by {} <{}>",
                g.login,
                g.name,
                g.email()
            ))
        }),
    };
    match result {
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
