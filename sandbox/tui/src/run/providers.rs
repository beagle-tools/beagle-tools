//! The AWS and GitHub identities as [`Credential`] providers, on top of
//! [`crate::aws`] (an STS session for the read-only role) and
//! [`crate::github`] (a one-repo installation token).
//!
//! ```text
//! github: Minter::current(now) ─▶ GH_TOKEN + git's env-only credential helper
//!   (commits by the plan's `author` when it sets one, else the identity's)
//!   or user mode: the plan's login (or the default), still on the stored
//!   list, then UserMinter::current() (gh auth token --user <login>, checked)
//! aws:    Session::start / refresh_if_needed ─▶ AWS_ACCESS_KEY_ID, …, AWS_REGION, …
//!   or SSO mode: SsoSession (export-credentials --profile <name>), same vars
//! ```

use std::time::Duration;

use time::OffsetDateTime;

use super::creds::Credential;
use crate::aws::sso::{Export, SsoSession};
use crate::aws::store::UserKey;
use crate::aws::sts::{Credentials, Session, Sts};
use crate::aws::Access;
use crate::github::user::{Gh, UserMinter};
use crate::github::{self, Minter};
use crate::plan::Author;

/// The sandbox's GitHub App for the plan's repo.
pub(crate) struct Github<'a> {
    minter: Minter<'a>,
    author: Option<Author>,
    vars: Vec<(String, String)>,
}

/// The variables as owned pairs, with the plan's `author` when it sets one.
fn owned(vars: Vec<(&'static str, String)>, author: Option<&Author>) -> Vec<(String, String)> {
    let vars = match author {
        Some(a) => github::env::with_author(vars, &a.name, &a.email),
        None => vars,
    };
    vars.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

impl std::fmt::Debug for Github<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Github").finish_non_exhaustive()
    }
}

impl<'a> Github<'a> {
    pub(crate) fn new(minter: Minter<'a>, author: Option<Author>) -> Self {
        Self {
            minter,
            author,
            vars: Vec::new(),
        }
    }
}

impl Credential for Github<'_> {
    fn name(&self) -> &'static str {
        "github"
    }

    fn refresh(&mut self, now: OffsetDateTime, _: Duration) -> Result<bool, String> {
        let grant = self.minter.current(now)?;
        let vars = owned(github::env::vars(grant), self.author.as_ref());
        let changed = vars != self.vars;
        self.vars = vars;
        Ok(changed)
    }

    fn env(&self) -> Vec<(String, String)> {
        self.vars.clone()
    }
}

/// Whether a login is still on the stored list.
pub(crate) type Listed<'a> = dyn Fn(&str) -> Result<(), String> + 'a;

/// [`Listed`] against the Keychain.
fn listed_in_keychain(login: &str) -> Result<(), String> {
    crate::github::logins::still_listed(&crate::github::keychain(), login)
}

/// User mode: one stored login, from the host's `gh`. Every round checks
/// the login is still on the list before taking its token.
pub(crate) struct GithubUser<'a> {
    minter: UserMinter<'a>,
    listed: &'a Listed<'a>,
    author: Option<Author>,
    vars: Vec<(String, String)>,
}

impl std::fmt::Debug for GithubUser<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GithubUser")
            .field("login", &self.minter.login())
            .finish_non_exhaustive()
    }
}

impl<'a> GithubUser<'a> {
    pub(crate) fn new(
        gh: &'a dyn Gh,
        login: &str,
        listed: &'a Listed<'a>,
        author: Option<Author>,
    ) -> Self {
        Self {
            minter: UserMinter::new(gh, login),
            listed,
            author,
            vars: Vec::new(),
        }
    }
}

impl Credential for GithubUser<'_> {
    fn name(&self) -> &'static str {
        "github"
    }

    fn refresh(&mut self, _: OffsetDateTime, _: Duration) -> Result<bool, String> {
        (self.listed)(self.minter.login())?;
        let grant = self.minter.current()?;
        let vars = owned(github::env::user_vars(grant), self.author.as_ref());
        let changed = vars != self.vars;
        self.vars = vars;
        Ok(changed)
    }

    fn env(&self) -> Vec<(String, String)> {
        self.vars.clone()
    }
}

/// The read-only AWS role, for a plan with an `AWS:` line in `## May`.
pub(crate) struct Aws<'a> {
    sts: &'a dyn Sts,
    key: UserKey,
    id: String,
    access: Access,
    session: Option<Session>,
}

impl std::fmt::Debug for Aws<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Aws")
            .field("id", &self.id)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

impl<'a> Aws<'a> {
    pub(crate) fn new(sts: &'a dyn Sts, key: UserKey, id: &str, access: Access) -> Self {
        Self {
            sts,
            key,
            id: id.to_owned(),
            access,
            session: None,
        }
    }
}

impl Credential for Aws<'_> {
    fn name(&self) -> &'static str {
        "aws"
    }

    fn refresh(&mut self, now: OffsetDateTime, wall_left: Duration) -> Result<bool, String> {
        if let Some(s) = &mut self.session {
            return s.refresh_if_needed(self.sts, &self.key, now, wall_left);
        }
        let s = Session::start(self.sts, &self.key, &self.id, &self.access, wall_left)?;
        self.session = Some(s);
        Ok(true)
    }

    fn env(&self) -> Vec<(String, String)> {
        aws_env(&self.access, self.session.as_ref().map(|s| &s.credentials))
    }
}

/// The plan's plain AWS settings, then the keys when there are some.
fn aws_env(access: &Access, creds: Option<&Credentials>) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = access
        .env()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    if let Some(c) = creds {
        for (k, v) in [
            ("AWS_ACCESS_KEY_ID", &c.access_key_id),
            ("AWS_SECRET_ACCESS_KEY", &c.secret_access_key),
            ("AWS_SESSION_TOKEN", &c.session_token),
        ] {
            vars.push((k.to_owned(), v.clone()));
        }
    }
    vars
}

/// SSO mode: the Mac's current login for the plan's `via profile <name>`.
pub(crate) struct AwsSso<'a> {
    export: &'a dyn Export,
    profile: String,
    access: Access,
    session: Option<SsoSession>,
}

impl std::fmt::Debug for AwsSso<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwsSso")
            .field("profile", &self.profile)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

impl<'a> AwsSso<'a> {
    pub(crate) fn new(export: &'a dyn Export, profile: &str, access: Access) -> Self {
        Self {
            export,
            profile: profile.to_owned(),
            access,
            session: None,
        }
    }
}

impl Credential for AwsSso<'_> {
    fn name(&self) -> &'static str {
        "aws"
    }

    fn refresh(&mut self, now: OffsetDateTime, _: Duration) -> Result<bool, String> {
        if let Some(s) = &mut self.session {
            return s.refresh_if_needed(self.export, now);
        }
        self.session = Some(SsoSession::start(self.export, &self.profile, now)?);
        Ok(true)
    }

    fn env(&self) -> Vec<(String, String)> {
        aws_env(&self.access, self.session.as_ref().map(|s| &s.credentials))
    }
}

/// The run's credentials: Claude always; GitHub as the plan's `as <login>`
/// or the default stored login when logins are stored (user mode), else the App when it is stored (without either
/// only public repos clone and nothing can be pushed); AWS when the plan
/// has an `AWS:` line (the role, or SSO mode with `via profile`). `Err` is
/// a `blocked_auth` reason.
pub(crate) fn for_run<'a>(
    checked: &super::Checked,
    pinned: Option<&crate::github::logins::Pick>,
    id: &str,
    http: Option<&'a crate::github::token::Reqwest>,
    log: &super::folder::Log,
) -> Result<Vec<Box<dyn Credential + 'a>>, String> {
    let mut list: Vec<Box<dyn Credential + 'a>> = vec![Box::new(super::creds::Claude::load(
        &crate::auth::keychain(),
    )?)];
    let store = crate::github::keychain();
    let author = crate::plan::author(&checked.text);
    if let Some(a) = &author {
        log.line(&format!(
            "github: commits by {} <{}> (the plan's author)",
            a.name, a.email
        ));
    }
    let mapping = if checked.repo.login.is_none() && pinned.is_none() {
        beagle_utils::gh::mapping::load().map_err(|e| format!("github: {e}"))?
    } else {
        None
    };
    let user = super::preflight::account(&store, &checked.repo, pinned, mapping.as_ref())?;
    if let Some(crate::github::logins::Pick { login, why }) = user {
        log.line(&format!(
            "github: as user {login} ({} for {}; gh's token for that login; the App is not used)",
            why.describe(),
            checked.repo.full()
        ));
        list.push(Box::new(GithubUser::new(
            &crate::github::user::GhCli,
            &login,
            &listed_in_keychain,
            author,
        )));
    } else {
        github_app(&mut list, checked, http, log, &store, author)?;
    }
    match crate::aws::plan::access(&checked.text)? {
        Some(access) if access.profile.is_some() => {
            let profile = access.profile.clone().unwrap_or_default();
            log.line(&format!(
                "aws: SSO mode, the Mac's current login for profile {profile}"
            ));
            let export: &'a crate::aws::sso::SsoCli = &SSO_CLI;
            list.push(Box::new(AwsSso::new(export, &profile, access)));
        }
        Some(access) => {
            let key = crate::aws::store::load(&crate::aws::store::keychain())
                .map_err(|e| format!("aws: {e}"))?;
            let sts: &'a crate::aws::sts::AwsCli = &crate::aws::sts::AwsCli;
            list.push(Box::new(Aws::new(sts, key, id, access)));
        }
        None => {}
    }
    Ok(list)
}

/// The host's AWS CLI, for SSO mode.
static SSO_CLI: std::sync::LazyLock<crate::aws::sso::SsoCli> =
    std::sync::LazyLock::new(crate::aws::sso::SsoCli::default);

/// The App, when one is stored.
fn github_app<'a>(
    list: &mut Vec<Box<dyn Credential + 'a>>,
    checked: &super::Checked,
    http: Option<&'a crate::github::token::Reqwest>,
    log: &super::folder::Log,
    store: &crate::github::Keychain,
    author: Option<Author>,
) -> Result<(), String> {
    match crate::github::load(store) {
        Ok(app) => {
            let http = http.ok_or("github: can't start an HTTPS client")?;
            let repo = crate::github::Repo::parse(&checked.repo.full())?;
            let minter = Minter::new(http, app, repo);
            list.push(Box::new(Github::new(minter, author)));
        }
        Err(e) if e.starts_with("no GitHub App stored") => {
            log.line(
                "no GitHub login or App stored: the agent can clone a public repo but not push",
            );
        }
        Err(e) => return Err(format!("github: {e}")),
    }
    Ok(())
}
