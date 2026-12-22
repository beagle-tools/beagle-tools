//! Tests for the prompt builders.
#![allow(clippy::unwrap_used)]

use super::test_pr::fixture_pr;
use super::*;

#[test]
fn prompt_contains_contract_and_diff() {
    let pr = fixture_pr();
    let ctx = ReviewContext {
        run_id: "run-1".into(),
        comments_file: "/tmp/run-1/comments.jsonl".into(),
        diff_text: "+ hello".into(),
        wants_summary: true,
        existing_summary: None,
        conventions: String::new(),
    };
    let prompt = build_prompt(&ctx, &pr, "focus on correctness");
    assert!(prompt.contains("tandem_comment"));
    assert!(prompt.contains("o/r"));
    assert!(prompt.contains("#42"));
    assert!(prompt.contains("focus on correctness"));
    assert!(prompt.contains("+ hello"));
    assert!(prompt.contains("never attempt to post to GitHub"));
    // The tag field is part of the contract the agent is shown.
    assert!(prompt.contains("coding-standards"));
    // No conventions in this fixture, so no empty heading for them.
    assert!(!prompt.contains("This repo's conventions"));
}

#[test]
fn conventions_land_above_the_review_instructions() {
    let pr = fixture_pr();
    let ctx = ReviewContext {
        run_id: "run-1".into(),
        comments_file: "/tmp/c.jsonl".into(),
        diff_text: String::new(),
        wants_summary: false,
        existing_summary: None,
        conventions: crate::conventions::block(&[crate::conventions::ConventionDoc {
            path: "AGENTS.md".into(),
            text: "no unwrap outside tests".into(),
            truncated: false,
        }]),
    };
    let prompt = build_prompt(&ctx, &pr, "be thorough");
    let rules = prompt.find("no unwrap outside tests").unwrap();
    let instructions = prompt.find("be thorough").unwrap();
    assert!(
        rules < instructions,
        "conventions must precede instructions"
    );
}

#[test]
fn summary_contract_is_opt_out_and_carries_the_existing_text() {
    let pr = fixture_pr();
    let mut ctx = ReviewContext {
        run_id: "run-1".into(),
        comments_file: "/tmp/run-1/comments.jsonl".into(),
        diff_text: "+ hello".into(),
        wants_summary: false,
        existing_summary: None,
        conventions: String::new(),
    };
    let off = build_prompt(&ctx, &pr, "go");
    assert!(!off.contains("tandem_summary"));

    ctx.wants_summary = true;
    let on = build_prompt(&ctx, &pr, "go");
    assert!(on.contains("tandem_summary"));
    assert!(!on.contains("already on this PR"));

    ctx.existing_summary = Some("the story so far".into());
    let revising = build_prompt(&ctx, &pr, "go");
    assert!(revising.contains("already on this PR"));
    assert!(revising.contains("the story so far"));
}

#[test]
fn resolve_prompt_lists_conflicted_files_and_carries_the_briefing() {
    let pr = fixture_pr();
    let mut ctx = ResolveContext {
        run_id: "run-9".into(),
        comments_file: "/tmp/run-9/comments.jsonl".into(),
        base_ref: "main".into(),
        conflicted: vec!["src/a.rs".into(), "src/b.rs".into()],
        briefing: None,
    };
    let fresh = build_resolve_prompt(&ctx, &pr, "keep it small");
    assert!(fresh.contains("PR #42 (Add thing) is being merged with `main`"));
    assert!(fresh.contains("- conflicted files:\n- src/a.rs\n- src/b.rs\n"));
    assert!(fresh.contains("- run id: run-9"));
    assert!(fresh.contains("Do NOT run `git commit`"));
    assert!(fresh.ends_with("## The reviewer's standing instructions\nkeep it small\n"));
    assert!(!fresh.contains("The analysis already written"));

    ctx.briefing = Some("keep both imports".into());
    let briefed = build_resolve_prompt(&ctx, &pr, "keep it small");
    assert!(briefed
        .contains("## The analysis already written for this conflict\nkeep both imports\n\n"));
}

#[test]
fn conflict_prompt_shows_each_base_patch_or_says_it_is_missing() {
    let pr = fixture_pr();
    let ctx = ConflictContext {
        run_id: "run-c".into(),
        comments_file: "/tmp/run-c/comments.jsonl".into(),
        files: vec![
            ConflictFile {
                path: "src/a.rs".into(),
                base_patch: Some("-old\n+new".into()),
            },
            ConflictFile {
                path: "logo.png".into(),
                base_patch: None,
            },
        ],
        diff_text: "+ mine".into(),
    };
    let prompt = build_conflict_prompt(&ctx, &pr);
    assert!(prompt.contains("PR #42 (Add thing) has MERGE CONFLICTS with `main`"));
    assert!(prompt.contains("- branch: feat -> main"));
    assert!(prompt.contains(
        "### src/a.rs\nBase-branch changes since branching:\n```diff\n-old\n+new\n```\n\n"
    ));
    assert!(prompt.contains("### logo.png\n(base patch unavailable — likely binary or huge)\n\n"));
    assert!(prompt.ends_with("## The PR's diff\n```diff\n+ mine\n```\n"));
}
