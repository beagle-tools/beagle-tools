//! The credential checks `run` and `resume` make before creating or
//! starting anything, so a run that couldn't deliver fails fast with the
//! fix instead of spending rounds.
//!
//! ```text
//! Claude's token stored? ── no ─▶ blocked_auth (exit 10)
//! the login: the plan's `as <login>`, else the first attempt's (resume),
//!   else github.toml's account for the plan's repo, else the default
//!   ── named or mapped but not stored ─▶ blocked_auth, one line with the fix
//! GitHub needed? (the plan has `## PRs`, or the last attempt stopped
//!                 blocked_auth on `github:`)
//!   ─▶ stored logins: the plan's `as <login>` (must be on the list) or
//!      the default; gh's token for it, checked with `gh api user`
//!   ─▶ no logins stored: the App, minting a token for the plan's repo
//!   ─▶ neither stored, or either fails ─▶ blocked_auth with the hint
//! AWS needed? (the plan has an `AWS:` line; other plans never touch AWS)
//!   ─▶ `via profile <name>`: export that login's keys, else blocked_auth
//!      with `aws sso login --profile <name>`
//!   ─▶ else the role: the assumer key is stored
//! ```

use time::OffsetDateTime;

use super::folder::State;
use crate::auth::SecretStore;
use crate::aws::sso::{Export, SsoCli, SsoSession};
use crate::aws::Access;
use crate::github::logins::{self, Pick};
use crate::github::user::{self, Gh};
use crate::github::{self, Credentials};
use crate::stop::StopReason;
use crate::{auth, plan};

/// What to run to give the sandbox a GitHub identity.
pub(crate) const HINT: &str = "set one with `beagle sandbox auth set-github-user <login>` \
     (or store the App with `beagle sandbox auth set-github`), then try again";

/// Whether this start needs a working GitHub credential: the plan lists
/// PRs, or `parent` (the last attempt) stopped on GitHub's auth.
pub(crate) fn needs_github(plan_text: &str, parent: Option<&State>) -> bool {
    let has_prs = plan::section(plan_text, "PRs")
        .is_some_and(|body| body.iter().any(|l| l.trim_start().starts_with("- ")));
    let github_block = parent.is_some_and(|s| {
        s.stop_reason.as_deref() == Some(StopReason::BlockedAuth.as_str())
            && s.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("github:"))
    });
    has_prs || github_block
}

/// Resolves the GitHub credential the run would use, as the runner does:
/// the login the plan names (`named`, its `as <login>`) or the default,
/// from the stored list, through `gh`; with no login stored, the App
/// through `mint_app`. `Err` is a `blocked_auth` reason, `github: …` with
/// the hint.
pub(crate) fn github(
    store: &dyn SecretStore,
    gh: &dyn Gh,
    named: Option<&str>,
    mint_app: &dyn Fn(Credentials) -> Result<(), String>,
) -> Result<(), String> {
    let fail = |e: String| format!("github: {e}\n  {HINT}");
    if let Some(n) = named {
        stored(store, n)?;
    }
    match logins::for_plan(store, named).map_err(fail)? {
        Some(login) => user::grant(gh, &login).map(|_| ()).map_err(fail),
        None => match github::load(store) {
            Ok(app) => mint_app(app).map_err(fail),
            Err(e) if e.starts_with("no GitHub App stored") => Err(fail(
                "no GitHub login or App stored: the agent could not push or open PRs".to_owned(),
            )),
            Err(e) => Err(fail(e)),
        },
    }
}

/// `login`, which the plan names (`as <login>`), is a stored login. `Err`
/// is one line, `github: …`, with the command that stores it.
pub(crate) fn stored(store: &dyn SecretStore, login: &str) -> Result<(), String> {
    let list = logins::load(store).map_err(|e| format!("github: {e}"))?;
    match list.for_plan(Some(login)) {
        Ok(_) => Ok(()),
        Err(_) => Err(format!(
            "github: `{login}` has no stored credentials in the sandbox ({}): run `beagle sandbox auth set-github-user {login}`",
            list.summary()
        )),
    }
}

/// The login a start of the plan whose `## Repo` is `repo` uses: its
/// `as <login>`, else `pinned` (the first attempt's, on a resume), else
/// `mapping`'s account for the repo, else the stored default. `None`
/// when no login is stored and none is named or mapped (the App). `Err`
/// is one line, `github: …`, with the command that stores the login.
pub(crate) fn account(
    store: &dyn SecretStore,
    repo: &super::plan_info::Repo,
    pinned: Option<&Pick>,
    mapping: Option<&beagle_utils::gh::mapping::Mapping>,
) -> Result<Option<Pick>, String> {
    let list = logins::load(store).map_err(|e| format!("github: {e}"))?;
    let named = repo.login.as_deref();
    let picked = if let (None, Some(p)) = (named, pinned) {
        list.listed(&p.login, p.why).map(Some)
    } else {
        let mapped = named
            .is_none()
            .then(|| plan::mapped_in(mapping, &repo.full()))
            .flatten();
        list.pick(named, mapped.as_ref().map(|(l, s)| (l.as_str(), *s)))
    };
    picked.map_err(|e| format!("github: {e}"))
}

/// Claude's token is stored. `Err` says what to run.
pub(crate) fn claude() -> Result<(), String> {
    super::creds::Claude::load(&auth::keychain()).map(|_| ())
}

/// The AWS credential a plan with an `AWS:` line would use: its profile's
/// current login (SSO mode), else the stored assumer key. Plans without
/// one pass untouched. `Err` is a `blocked_auth` reason, `aws: …`.
pub(crate) fn aws(
    plan_text: &str,
    store: &dyn SecretStore,
    export: &dyn Export,
    now: OffsetDateTime,
) -> Result<(), String> {
    let fail = |e: String| format!("aws: {e}");
    match crate::aws::plan::access(plan_text).map_err(fail)? {
        None => Ok(()),
        Some(Access {
            profile: Some(p), ..
        }) => SsoSession::start(export, &p, now).map(|_| ()).map_err(fail),
        Some(_) => crate::aws::store::load(store).map(|_| ()).map_err(fail),
    }
}

/// The live checks for a start of `repo` with `plan_text`: Claude's token
/// always, AWS when the plan has an `AWS:` line, the login ([`account`])
/// always, GitHub's token when [`needs_github`]. Returns the login the run
/// uses. `Err` is a `blocked_auth` reason.
pub(crate) fn check(
    plan_text: &str,
    repo: &str,
    parent: Option<&State>,
    pinned: Option<&Pick>,
) -> Result<Option<Pick>, String> {
    claude()?;
    aws(
        plan_text,
        &crate::aws::store::keychain(),
        &SsoCli::default(),
        OffsetDateTime::now_utc(),
    )?;
    let plan_repo = super::plan_info::Repo::from_plan(plan_text)?;
    let mapping = if plan_repo.login.is_none() && pinned.is_none() {
        beagle_utils::gh::mapping::load().map_err(|e| format!("github: {e}"))?
    } else {
        None
    };
    // A login the plan names or maps must be stored, PRs or not.
    let pick = account(&github::keychain(), &plan_repo, pinned, mapping.as_ref())?;
    if !needs_github(plan_text, parent) {
        return Ok(pick);
    }
    let repo = github::Repo::parse(repo)?;
    let mint = |app: Credentials| {
        let http = github::token::Reqwest::new()?;
        github::Minter::new(&http, app, repo.clone())
            .current(OffsetDateTime::now_utc())
            .map(|_| ())
    };
    let login = pick.as_ref().map(|p| p.login.as_str());
    github(&github::keychain(), &user::GhCli, login, &mint)?;
    Ok(pick)
}

#[cfg(test)]
#[path = "tests_preflight.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_preflight_account.rs"]
mod tests_account;
