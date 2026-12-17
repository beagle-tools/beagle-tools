//! Running an allowed read: which repo, its GitHub login, and the audit
//! line.
//!
//! ```text
//! --repo R ─▶ R (any repo: reads only)
//! none ─▶ a lead: its record's folder's origin ; anyone else: refused
//! check(words) ─▶ refused? audit gh.read refused, exit 1
//! rule file for R ─▶ gh_user? `with_token` (sh fetches the token) : plain gh
//! gh <sub> <args…> --repo R (stdout/stderr pass through)
//!   ─▶ audit gh.read ok|error { repo, sub, login_mapped } ─▶ gh's exit code
//! ```
//!
//! The audit line never holds an argument beyond the command itself.

use serde_json::json;

use super::{argv, check, repo_name};
use crate::ghapi::run::Failure;
use crate::lead::gh_user::with_token;
use crate::lead::{Actor, Crew};
use crate::repo_rules;

/// What one read's audit line says.
#[derive(Debug, Default)]
struct Seen {
    project: String,
    repo: Option<String>,
    sub: Option<&'static str>,
    mapped: bool,
}

impl Crew<'_> {
    /// `beagle crew gh <sub> [--repo R] <args>`: runs `gh <sub> <args>
    /// --repo R` as R's login when [`super::check`] allows it. `Ok` is
    /// gh's exit code; `Err` a refusal or a failure to run, in one line.
    pub fn gh_read(&self, repo: Option<&str>, words: &[String]) -> Result<i32, String> {
        let mut seen = Seen::default();
        let result = self.gh_read_seen(repo, words, &mut seen);
        let (outcome, reason) = match &result {
            Ok(0) => ("ok", None),
            Ok(code) => ("error", Some(format!("gh exited {code}"))),
            Err(Failure::Refused(r) | Failure::NotAllowed(r)) => ("refused", Some(r.clone())),
            Err(Failure::Error(e)) => ("error", Some(e.clone())),
            Err(Failure::Lookup { why, .. }) => ("error", Some(why.clone())),
        };
        let mut detail = json!({
            "repo": seen.repo,
            "sub": seen.sub,
            "login_mapped": seen.mapped,
        });
        if let (Some(r), Some(map)) = (reason, detail.as_object_mut()) {
            map.insert("reason".to_owned(), r.into());
        }
        self.audit("gh.read", &seen.project, None, outcome, detail);
        result.map_err(|f| match f {
            Failure::Refused(r) | Failure::NotAllowed(r) => format!("gh refused: {r}"),
            Failure::Error(e) | Failure::Lookup { why: e, .. } => format!("gh: {e}"),
        })
    }

    fn gh_read_seen(
        &self,
        repo: Option<&str>,
        words: &[String],
        seen: &mut Seen,
    ) -> Result<i32, Failure> {
        let (project, repo) = self.read_repo(repo)?;
        seen.project = project;
        seen.repo = Some(repo.clone());
        let read = check(words).map_err(Failure::NotAllowed)?;
        seen.sub = Some(read.sub);
        let token = self.repo_login(&repo).map_err(Failure::Error)?;
        seen.mapped = token.is_some();
        let gh = self.gh_program(token.as_ref());
        let run = self
            .host
            .run_gh(&with_token(argv(&gh, &read, &repo), token), false)
            .map_err(Failure::Error)?;
        Ok(run.code)
    }

    /// The project to audit under (empty when none) and the repo to read
    /// (lower-cased): `asked`, else a lead's own.
    fn read_repo(&self, asked: Option<&str>) -> Result<(String, String), Failure> {
        let refuse = |r: &str| Failure::Refused(r.to_owned());
        let asked = match asked {
            Some(a) => Some(repo_name(a).ok_or_else(|| refuse("--repo: give OWNER/REPO"))?),
            None => None,
        };
        match (self.actor, asked) {
            (Actor::Lead, None) => self.lead_repo(),
            (Actor::Lead, Some(repo)) => {
                let caller = self
                    .brain_caller()
                    .map_err(|_| refuse("no lead found for this session"))?;
                Ok((caller.project, repo))
            }
            (_, None) => Err(refuse("give --repo <owner>/<repo>: the repo to read")),
            (_, Some(repo)) => {
                let project = self
                    .state
                    .lead_projects()
                    .into_iter()
                    .filter_map(|p| self.state.read_lead(&p).ok().flatten())
                    .find(|r| repo_rules::origin(&r.dir).as_deref() == Some(repo.as_str()))
                    .map(|r| r.project)
                    .unwrap_or_default();
                Ok((project, repo))
            }
        }
    }
}
