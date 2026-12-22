//! The identity keys crew set in a lead's clone, marked so crew takes them
//! back when the repo's rule stops naming an identity (`crew/docs/design.md`,
//! "Repo identity").
//!
//! ```text
//! launch ─▶ keys marked in beagle-crew.identity that the rule no longer sets
//!            ─▶ git config --local --unset(-all) ─▶ audit identity.cleared
//!        ─▶ mark what the rule sets now ─▶ apply it (gh_user.rs)
//! ```

use std::path::Path;

use serde_json::json;

use super::gh_user::CREDENTIAL_KEY;
use super::Crew;
use crate::brain::git::git;
use crate::repo_rules::Policy;

/// The repo-local key listing what crew set: `author` (`user.name`,
/// `user.email`) and `credential` (the github.com credential helper).
pub const MARK_KEY: &str = "beagle-crew.identity";

impl Crew<'_> {
    /// Unsets the identity keys crew marked in `dir` that `policy` no
    /// longer sets, and marks the ones it sets now. Audits
    /// `identity.cleared` when it unset any. Keys crew never marked (the
    /// user's own, or set before crew marked them) are left alone.
    pub(super) fn mark_identity(&self, project: &str, session: &str, policy: &Policy, dir: &Path) {
        let id = policy.identity();
        let author = id.is_some();
        let credential = id.and_then(|i| i.gh_user.as_ref()).is_some();
        let marked = git(dir, &["config", "--local", "--get", MARK_KEY]).unwrap_or_default();
        let had = |what: &str| marked.split_whitespace().any(|m| m == what);
        let mut cleared = Vec::new();
        if had("author") && !author {
            for key in ["user.name", "user.email"] {
                let _ = git(dir, &["config", "--local", "--unset-all", key]);
                cleared.push(key);
            }
        }
        if had("credential") && !credential {
            let _ = git(dir, &["config", "--local", "--unset-all", CREDENTIAL_KEY]);
            cleared.push(CREDENTIAL_KEY);
        }
        let now: Vec<&str> = [("author", author), ("credential", credential)]
            .into_iter()
            .filter_map(|(what, set)| set.then_some(what))
            .collect();
        let _ = if now.is_empty() {
            git(dir, &["config", "--local", "--unset-all", MARK_KEY])
        } else {
            git(dir, &["config", "--local", MARK_KEY, &now.join(" ")])
        };
        if !cleared.is_empty() {
            self.audit(
                "identity.cleared",
                project,
                Some(session),
                "ok",
                json!({ "keys": cleared, "repo": policy.repo }),
            );
        }
    }
}
