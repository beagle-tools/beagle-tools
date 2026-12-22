//! A lead's repo, pinned (`crew/docs/design.md`, "Repo rules"): rules come
//! from the clone's `origin`, which the lead itself can change, so every
//! launch checks it against the repo the lead is for.
//!
//! ```text
//! expected repo: crew.toml [projects.X] repo ─▶ else the record's pinned "repo"
//!                (the origin at its first start; null: it had none) ─▶ else none yet
//! launch (start, resume, --fresh) ─▶ origin's owner/repo == expected? ─▶ rules, pin it
//!                                  └─ no ─▶ refuse in one line, limit.refused "origin"
//! ```

use serde_json::{json, Value};

use super::seat::Seat;
use super::Crew;
use crate::repo_rules::{repo_of_url, Policy};
use crate::state::LeadRecord;
use crate::workdir::clone_url;

/// The record key holding the pinned `owner/repo` (null: no origin).
const KEY: &str = "repo";

/// Pins `policy`'s repo (its folder's origin at this launch) in `rec`.
pub(super) fn pin(rec: &mut LeadRecord, policy: &Policy) {
    if Seat::of(rec) == Seat::Manager {
        return;
    }
    rec.extra.insert(
        KEY.to_owned(),
        policy.repo.clone().map_or(Value::Null, Value::from),
    );
}

impl Crew<'_> {
    /// `Ok` when `project`'s folder (its `policy.repo`) is the repo the
    /// lead is for: crew.toml's `repo`, else the one pinned at its first
    /// start. Refuses and audits otherwise.
    pub(super) fn check_origin(&self, project: &str, policy: &Policy) -> Result<(), String> {
        let Some((want, from)) = self.expected_repo(project)? else {
            return Ok(());
        };
        if policy.repo == want {
            return Ok(());
        }
        let name = |r: &Option<String>| r.clone().unwrap_or_else(|| "no origin".to_owned());
        Err(self.refuse(
            project,
            "origin",
            format!(
                "{project}: its folder's origin is {}, but {from} says {}; crew won't apply \
                 another repo's rules. Put origin back, or change [projects.{project}] repo \
                 in crew.toml",
                name(&policy.repo),
                name(&want),
            ),
            json!({ "origin": policy.repo, "expected": want }),
        ))
    }

    /// The repo `project`'s lead is for, and where that came from:
    /// crew.toml's `repo`, else the pin in its record (`Some(None)`: it
    /// started with no origin). `None` before its first start.
    #[allow(clippy::type_complexity)]
    fn expected_repo(
        &self,
        project: &str,
    ) -> Result<Option<(Option<String>, &'static str)>, String> {
        let configured = self
            .config
            .projects
            .get(project)
            .and_then(|p| p.repo.as_deref());
        if let Some(r) = configured
            .and_then(clone_url)
            .as_deref()
            .and_then(repo_of_url)
        {
            return Ok(Some((Some(r), "crew.toml")));
        }
        let pinned = self
            .state
            .read_lead(project)?
            .and_then(|rec| rec.extra.get(KEY).cloned());
        Ok(pinned.map(|v| (v.as_str().map(str::to_owned), "its first start")))
    }
}
