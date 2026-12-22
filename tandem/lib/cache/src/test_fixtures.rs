//! Fixtures shared by this crate's tests.
#![allow(clippy::unwrap_used)]

use chrono::Utc;
use tandem_core::github::{PrState, PullRequest, RepoRef, User};

/// A PR in `repo` with `number` and `state`, updated now.
pub(crate) fn sample_pr(repo: &RepoRef, number: u64, state: PrState) -> PullRequest {
    PullRequest {
        repo: repo.clone(),
        number,
        title: format!("PR {number}"),
        body: String::new(),
        state,
        draft: false,
        author: User {
            login: "matt".into(),
            avatar_url: None,
        },
        head_ref: "feat".into(),
        head_sha: "abc123".into(),
        base_ref: "main".into(),
        additions: 1,
        deletions: 2,
        changed_files: 1,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        labels: vec![],
        mergeable_state: None,
        requested_reviewers: vec![],
        node_id: None,
        review_decision: None,
        checks_state: None,
        unresolved_threads: 0,
    }
}

/// `o/r`, the repo every fixture lives in.
pub(crate) fn repo() -> RepoRef {
    RepoRef::parse("o/r").unwrap()
}
