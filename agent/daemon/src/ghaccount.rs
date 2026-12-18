//! The GitHub account a run signs in as, from the repo it is about.
//!
//! ```text
//! the run's repo, first found:
//!   1. a param that names one (PR URL, owner/repo#n, owner/repo),
//!      the manifest's declared params first, then the rest
//!   2. the parent run's `github-account` (a `--parent` run with no repo)
//!   3. the workdir's `origin` remote, when it is on github.com
//!        │
//!        ▼  beagle_utils::gh::mapping (~/.config/beagle/github.toml)
//!   login + source ── gh auth token -u <login> ──▶ GH_TOKEN in the run's
//!                                                  private env file, and
//!                                                  data/<run>/github-account
//! ```
//!
//! Authentication only: nothing about what the run does changes, the gh
//! write guard stays as it is, and no account ever goes in a manifest. A
//! run whose manifest sets `GH_TOKEN` (or `GITHUB_TOKEN`) through `env:` or
//! `env_file:` keeps it. Every miss — no repo, no file, no match, no token —
//! leaves the run on gh's own account, as before; a failure is one log line.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use agent_core::types::{AgentSpec, Run};
use beagle_utils::gh::mapping::{self, Mapping};
use beagle_utils::gh::{valid_login, RepoRef};

/// The file in a run's data dir naming the account it signed in as (the
/// login only, never the token); child runs inherit it.
pub(crate) const ACCOUNT_FILE: &str = "github-account";

/// How long `gh auth token` and `git remote get-url` may take at spawn.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Largest `env_file` or `github-account` file read.
const MAX_READ: u64 = 1 << 20;

/// What a run gets: the token to export, and the line to log.
#[derive(Default)]
pub(crate) struct Signin {
    /// `GH_TOKEN` for the run; `None` leaves gh's own account.
    pub(crate) token: Option<String>,
    /// One line for the run's events, when there is something to say.
    pub(crate) line: Option<String>,
}

impl fmt::Debug for Signin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signin")
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("line", &self.line)
            .finish()
    }
}

/// What the run is about, for the account lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    /// A repo, from a param or the workdir's remote.
    Repo(RepoRef),
    /// The parent run's account (its `github-account` file).
    Parent { run: String, login: String },
}

/// [`decide`] with the real mapping file, `git` and `gh`.
pub(crate) fn for_spawn(spec: &AgentSpec, run: &Run, data_dir: &Path, workdir: &Path) -> Signin {
    let mapping = mapping::load();
    let token =
        |login: &str| beagle_utils::gh::token_for(login, LOOKUP_TIMEOUT).map_err(|e| e.to_string());
    decide(spec, run, data_dir, workdir, mapping, &origin_url, &token)
}

/// The account `run` signs in as. `data_dir` is the run's own (its
/// parent's is a sibling); `mapping` is the user's file as read;
/// `origin` gives a workdir's `origin` URL; `token` gh's token for a
/// login. Writes [`ACCOUNT_FILE`] when a token is found.
pub(crate) fn decide(
    spec: &AgentSpec,
    run: &Run,
    data_dir: &Path,
    workdir: &Path,
    mapping: Result<Option<Mapping>, mapping::Error>,
    origin: &dyn Fn(&Path) -> Option<String>,
    token: &dyn Fn(&str) -> Result<String, String>,
) -> Signin {
    if let Some(how) = preset_token(spec) {
        return Signin {
            token: None,
            line: Some(format!("github: GH_TOKEN kept from the manifest's {how}")),
        };
    }
    let mapping = match mapping {
        Ok(Some(m)) => m,
        Ok(None) => return Signin::default(),
        Err(e) => {
            return Signin {
                token: None,
                line: Some(format!("github: {e}; using gh's own account")),
            }
        }
    };
    let (login, why) = match find_repo(spec, run, data_dir, workdir, origin) {
        None => return Signin::default(),
        Some(Found::Parent { run, login }) => (login, format!("parent for run {run}")),
        Some(Found::Repo(repo)) => match mapping.resolve(&repo) {
            Some((login, source)) => (login.to_owned(), format!("{source} for {repo}")),
            None => {
                return Signin {
                    token: None,
                    line: Some(format!(
                        "github: no account mapped for {repo}; using gh's own account"
                    )),
                }
            }
        },
    };
    match token(&login) {
        Ok(t) => {
            let written = std::fs::create_dir_all(data_dir).and_then(|()| {
                beagle_utils::fs::write_atomic(data_dir.join(ACCOUNT_FILE), login.as_bytes())
            });
            let note = written
                .err()
                .map(|e| format!("; can't record it for child runs: {e}"))
                .unwrap_or_default();
            Signin {
                token: Some(t),
                line: Some(format!("github: {login} ({why}){note}")),
            }
        }
        Err(e) => Signin {
            token: None,
            line: Some(format!(
                "github: no token for {login} ({why}): {e}; using gh's own account"
            )),
        },
    }
}

/// Where the run's repo comes from, in the order spec'd: a param, the
/// parent's account, the workdir's remote.
pub(crate) fn find_repo(
    spec: &AgentSpec,
    run: &Run,
    data_dir: &Path,
    workdir: &Path,
    origin: &dyn Fn(&Path) -> Option<String>,
) -> Option<Found> {
    let pairs = crate::runenv::declared_pairs(run.params.as_deref());
    let declared = spec
        .params
        .iter()
        .filter_map(|p| pairs.iter().find(|(k, _)| *k == p.name));
    let rest = pairs
        .iter()
        .filter(|(k, _)| !spec.params.iter().any(|p| p.name == *k));
    if let Some(repo) = declared.chain(rest).find_map(|(_, v)| RepoRef::parse(v)) {
        return Some(Found::Repo(repo));
    }
    if let Some(parent) = &run.parent_run_id {
        let file = data_dir.parent().map(|d| d.join(parent).join(ACCOUNT_FILE));
        if let Some(login) = file.as_deref().and_then(read_small) {
            let login = login.trim();
            if valid_login(login) {
                return Some(Found::Parent {
                    run: parent.clone(),
                    login: login.to_owned(),
                });
            }
        }
    }
    origin(workdir)
        .and_then(|url| RepoRef::parse(&url))
        .map(Found::Repo)
}

/// `env:` or `env_file:` when the manifest already sets the token.
fn preset_token(spec: &AgentSpec) -> Option<&'static str> {
    const NAMES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];
    if NAMES.iter().any(|n| spec.env.contains_key(*n)) {
        return Some("env");
    }
    let text = spec.env_file.as_deref().and_then(read_small)?;
    text.lines()
        .map(|l| l.trim_start().trim_start_matches("export ").trim_start())
        .any(|l| {
            NAMES.iter().any(|n| {
                l.strip_prefix(n)
                    .is_some_and(|r| r.trim_start().starts_with('='))
            })
        })
        .then_some("env_file")
}

/// A small file's text; `None` when missing, too big or unreadable.
fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.len() <= MAX_READ)
        .then(|| std::fs::read_to_string(path).ok())
        .flatten()
}

/// `git -C <workdir> remote get-url origin`, bounded.
fn origin_url(workdir: &Path) -> Option<String> {
    let mut cmd = beagle_utils::process::command("git");
    cmd.arg("-C")
        .arg(workdir)
        .args(["remote", "get-url", "origin"]);
    let out = beagle_utils::process::output_with_timeout(&mut cmd, LOOKUP_TIMEOUT).ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
#[path = "tests/ghaccount.rs"]
mod tests;
