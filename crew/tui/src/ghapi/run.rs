//! Running an allowed `gh api` call: whose repo it is, the allowlist, the
//! repo's GitHub login, and the audit line.
//!
//! ```text
//! a lead ─▶ its record's folder ─▶ origin ─▶ own repo (--repo, if given, must be it)
//! anyone else ─▶ --repo, the origin of some lead's folder ─▶ own repo
//! classify(args, own) ─▶ refused? audit gh.api refused, exit 1
//! rule file for own ─▶ gh_user? `with_token` (sh fetches the token) : plain gh
//! a mutation ─▶ node(thread) lookup as that login ─▶ its repo must be own
//! gh api <args> (stdout/stderr pass through) ─▶ audit gh.api ok|error ─▶ gh's exit code
//! ```
//!
//! The audit line names the repo, the kind and the endpoint (a path or a
//! mutation's name), never a field's value or a body.

use std::path::PathBuf;

use serde_json::json;

use super::{allowed, classify, Call, Kind};
use crate::lead::gh_user::with_token;
use crate::lead::{Actor, Crew};
use crate::repo_rules;

/// The read crew runs, as the same login, before a review-thread mutation:
/// which repo the thread is in.
const THREAD_QUERY: &str = "query($id:ID!){ node(id:$id){ ... on PullRequestReviewThread \
     { repository { nameWithOwner } } } }";

/// What one call's audit line says.
#[derive(Debug, Default)]
struct Seen {
    project: String,
    repo: Option<String>,
    kind: Option<Kind>,
    endpoint: Option<String>,
}

impl Crew<'_> {
    /// `beagle crew gh api [--repo R] <args>`: runs `gh api <args>` as the
    /// own repo's login when the allowlist ([`super::classify`]) allows
    /// it. `Ok` is gh's exit code; `Err` a refusal or a failure to run,
    /// in one line.
    pub fn gh_api(&self, repo: Option<&str>, args: &[String]) -> Result<i32, String> {
        let mut seen = Seen::default();
        let result = self.gh_api_seen(repo, args, &mut seen);
        let (outcome, reason) = match &result {
            Ok(0) => ("ok", None),
            Ok(code) => ("error", Some(format!("gh exited {code}"))),
            Err(Failure::Refused(r) | Failure::NotAllowed(r)) => ("refused", Some(r.clone())),
            Err(Failure::Error(e)) => ("error", Some(e.clone())),
            Err(Failure::Lookup { code, .. }) => (
                "error",
                Some(format!("the review thread lookup: gh exited {code}")),
            ),
        };
        let mut detail = json!({
            "repo": seen.repo,
            "kind": seen.kind.map(Kind::as_str),
            "endpoint": seen.endpoint,
        });
        if let (Some(r), Some(map)) = (reason, detail.as_object_mut()) {
            map.insert("reason".to_owned(), r.into());
        }
        self.audit("gh.api", &seen.project, None, outcome, detail);
        result.map_err(|f| match f {
            Failure::Refused(r) => format!("gh api refused: {r}"),
            Failure::NotAllowed(r) => {
                let own = seen.repo.as_deref().unwrap_or_default();
                format!("gh api refused: {r}. {}", allowed(own))
            }
            Failure::Error(e) => format!("gh api: {e}"),
            Failure::Lookup { why, .. } => format!("gh api: looking up the review thread: {why}"),
        })
    }

    fn gh_api_seen(
        &self,
        repo: Option<&str>,
        args: &[String],
        seen: &mut Seen,
    ) -> Result<i32, Failure> {
        let (project, own) = self.own_repo(repo)?;
        seen.project = project;
        seen.repo = Some(own.clone());
        let call: Call = classify(args, &own).map_err(|r| {
            seen.kind = r.kind;
            seen.endpoint.clone_from(&r.endpoint);
            Failure::NotAllowed(r.reason)
        })?;
        seen.kind = Some(call.kind);
        seen.endpoint = Some(call.endpoint.clone());
        let token = self.repo_login(&own).map_err(Failure::Error)?;
        let gh = self.gh_program(token.as_ref());
        if let Some(thread) = &call.thread {
            self.thread_repo_is(thread, &own, &gh, token.clone())?;
        }
        let mut command = vec![gh, "api".to_owned()];
        command.extend(args.iter().cloned());
        let run = self
            .host
            .run_gh(&with_token(command, token), false)
            .map_err(Failure::Error)?;
        Ok(run.code)
    }

    /// The caller's project (empty when none) and own repo (lower-cased).
    fn own_repo(&self, asked: Option<&str>) -> Result<(String, String), Failure> {
        let refuse = |r: String| Failure::Refused(r);
        match self.actor {
            Actor::Lead => {
                let (project, own) = self.lead_repo()?;
                match asked {
                    Some(a) if !a.eq_ignore_ascii_case(&own) => Err(refuse(format!(
                        "--repo {a}: a lead calls only its own repo, {own}"
                    ))),
                    _ => Ok((project, own)),
                }
            }
            Actor::Manager | Actor::User | Actor::Watcher | Actor::Sweep => {
                let asked = asked.ok_or_else(|| {
                    refuse("give --repo <owner>/<repo>: the repo of one of crew's leads".into())
                })?;
                let want = asked.to_ascii_lowercase();
                self.state
                    .lead_projects()
                    .into_iter()
                    .filter_map(|p| self.state.read_lead(&p).ok().flatten())
                    .find(|r| repo_rules::origin(&r.dir).as_deref() == Some(want.as_str()))
                    .map(|r| (r.project, want.clone()))
                    .ok_or_else(|| refuse(format!("--repo {asked}: no crew lead works in it")))
            }
        }
    }

    /// The calling lead's project and repo: its record's folder's
    /// `origin` (lower-cased), never a claim.
    pub(crate) fn lead_repo(&self) -> Result<(String, String), Failure> {
        let refuse = |r: String| Failure::Refused(r);
        let caller = self
            .brain_caller()
            .map_err(|_| refuse("no lead found for this session".into()))?;
        let project = caller.project;
        let dir = self
            .state
            .read_lead(&project)
            .map_err(Failure::Error)?
            .map(|r| r.dir)
            .ok_or_else(|| refuse(format!("no lead recorded for `{project}`")))?;
        let own = repo_rules::origin(&dir)
            .ok_or_else(|| refuse(format!("{}: no GitHub `origin` remote", dir.display())))?;
        Ok((project, own))
    }

    /// The login and gh for [`with_token`] when the rule file for `own`
    /// names a `gh_user`; `None` runs plain gh.
    pub(crate) fn repo_login(&self, own: &str) -> Result<Option<(String, PathBuf)>, String> {
        let files = repo_rules::load_dir(&repo_rules::dir(self.config, self.config_path))
            .map_err(|p| format!("the repo rules: {}", p.join("; ")))?;
        let Some(login) = repo_rules::find(&files, own)
            .and_then(|f| f.identity.as_ref())
            .and_then(|id| id.gh_user.clone())
        else {
            return Ok(None);
        };
        let gh = self
            .host
            .gh_path()
            .ok_or("can't find `gh`: is the GitHub CLI installed? (brew install gh)")?;
        Ok(Some((login, gh)))
    }

    /// The gh to run: the login's (from [`Self::repo_login`]), else the
    /// one on `PATH`, else plain `gh`.
    pub(crate) fn gh_program(&self, token: Option<&(String, PathBuf)>) -> String {
        token
            .map(|(_, gh)| gh.clone())
            .or_else(|| self.host.gh_path())
            .map_or_else(|| "gh".to_owned(), |p| p.display().to_string())
    }

    /// Refuses unless review thread `thread` is in `own`, asked as the
    /// same login the mutation would run as.
    fn thread_repo_is(
        &self,
        thread: &str,
        own: &str,
        gh: &str,
        token: Option<(String, PathBuf)>,
    ) -> Result<(), Failure> {
        let argv = [
            gh,
            "api",
            "graphql",
            "-f",
            &format!("query={THREAD_QUERY}"),
            "-f",
            &format!("id={thread}"),
            "--jq",
            ".data.node.repository.nameWithOwner",
        ]
        .map(str::to_owned)
        .to_vec();
        let run = self
            .host
            .run_gh(&with_token(argv, token), true)
            .map_err(Failure::Error)?;
        if run.code != 0 {
            let why = run.stderr.lines().map(str::trim).find(|l| !l.is_empty());
            return Err(Failure::Lookup {
                code: run.code,
                why: why.unwrap_or("gh failed").to_owned(),
            });
        }
        match run.stdout.trim() {
            "" => Err(Failure::Refused(
                "that id is not a pull request review thread".to_owned(),
            )),
            repo if repo.eq_ignore_ascii_case(own) => Ok(()),
            repo => Err(Failure::Refused(format!(
                "the review thread is in {repo}, not {own}"
            ))),
        }
    }
}

/// Why a call didn't run.
#[derive(Debug)]
pub(crate) enum Failure {
    /// Not this session's repo, or no repo crew knows.
    Refused(String),
    /// Not on the allowlist (the refusal says what is).
    NotAllowed(String),
    /// Something failed on the way.
    Error(String),
    /// The thread lookup failed: gh's exit code and first stderr line
    /// (shown to the caller, not audited: it may quote the id).
    Lookup {
        /// gh's exit code.
        code: i32,
        /// Its first stderr line.
        why: String,
    },
}
