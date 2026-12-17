//! The lead prompt's "Getting a PR merged" routine (task 17): every lead
//! that opens pull requests drives its PR to merged, and only a lead
//! allowed to merge is told to merge.

use super::prompts::ctx;
use super::repo_rules::policy;
use crate::prompts::{render, Role};
use crate::repo_rules::Merge;

fn lead(merge: Merge) -> String {
    let mut c = ctx(false);
    c.repo = policy(merge, false);
    render(Role::Lead, &c)
}

#[test]
fn a_lead_that_opens_prs_drives_them_to_merged() {
    for merge in [Merge::Never, Merge::WhenReady] {
        let text = lead(merge);
        for phrase in [
            "## Getting a PR merged",
            "keep asking \"what does this PR need to get merged?\"",
            "**CI red**: read the failed job's log",
            "the same\n  failure twice is real",
            "resolve every thread",
            "never\n  rebase a pushed branch",
            "**A human review is required**: request it",
            "never sit idle on an open PR",
        ] {
            assert!(text.contains(phrase), "{merge:?}: missing {phrase:?}");
        }
    }
}

#[test]
fn only_a_lead_allowed_to_merge_is_told_to_merge() {
    let when_ready = lead(Merge::WhenReady);
    assert!(when_ready.contains("merge it yourself, exactly\n  as they say"));
    assert!(!when_ready.contains("block the task asking the user to merge it.\n- **Otherwise**"));
    let never = lead(Merge::Never);
    assert!(!never.contains("merge it yourself"));
    assert!(never.contains("**Everything is green**: block the task asking the user to merge it."));
    // A push-main lead opens no PRs: no routine.
    assert!(!lead(Merge::PushMain).contains("## Getting a PR merged"));
}

#[test]
fn a_path_filtered_skip_is_not_a_failure() {
    let mut c = ctx(true);
    c.repo = policy(Merge::WhenReady, false);
    let text = render(Role::Lead, &c);
    assert!(text.contains("pending, cancelled or missing, do not merge"));
    assert!(text.contains("A job skipped because the change doesn't touch it"));
}
