//! pr-review's posting step (`scripts/pr-approve.sh`) against a fake `gh`:
//! it posts an approval pinned to the reviewed commit only for an approve
//! decision whose gates still hold, posts nothing otherwise, never twice,
//! and only records it under `dry_run`. Plus the reviewer prompt's half of
//! the contract.

#![allow(clippy::unwrap_used)]

mod common;

use common::pr_review::{approve, lgtm, log, rig, Pr, HEAD, OLD};
use common::{examples, Outcome, Rig};
use serde_json::{json, Value};

/// Runs pr-approve on `decision` against `pr`.
fn run(pr: &Pr, decision: &Value) -> (Rig, Outcome) {
    let mut rig = rig();
    pr.serve(&rig);
    let out = approve(&mut rig, decision);
    (rig, out)
}

/// The step ended cleanly without posting, saying `why`.
fn held(pr: &Pr, decision: &Value, why: &str) {
    let (rig, out) = run(pr, decision);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains(why), "{}", out.stdout);
    assert_eq!(log(&rig, "post.log"), None, "posted: {why}");
}

/// The one approval posted, one argument per line.
fn posted(rig: &Rig) -> Vec<String> {
    log(rig, "post.log")
        .unwrap()
        .split('\n')
        .map(str::to_owned)
        .collect()
}

#[test]
fn an_approve_decision_posts_lgtm_pinned_to_the_reviewed_commit() {
    let (rig, out) = run(&Pr::default(), &lgtm());
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    let args = posted(&rig);
    let want = [
        "api",
        "-X",
        "POST",
        "repos/acme/widgets/pulls/12/reviews",
        "-f",
        "event=APPROVE",
        "-f",
        &format!("commit_id={HEAD}"),
        "-f",
        "body=LGTM",
    ];
    assert_eq!(&args[..want.len()], want);
    assert!(out.stdout.contains("approved acme/widgets#12 at 1111111"));
}

#[test]
fn approve_with_notes_posts_every_note() {
    let mut decision = lgtm();
    decision["action"] = json!("approve_with_notes");
    decision["notes"] = json!([
        "Approved, but please address: rename this (from @alice)",
        "Merge after #192",
    ]);
    let (rig, out) = run(&Pr::default(), &decision);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    let body = log(&rig, "post.log").unwrap();
    assert!(
        body.contains(
            "body=LGTM, with notes:\n\n- Approved, but please address: rename this (from @alice)\n- Merge after #192"
        ),
        "{body}"
    );

    decision["notes"] = json!([]);
    let (_, out) = run(&Pr::default(), &decision);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("needs at least one note"));
}

#[test]
fn a_tandem_decision_posts_nothing() {
    let mut decision = lgtm();
    decision["action"] = json!("tandem");
    decision["summary"] = json!("I disagree with @alice's comment");
    held(&Pr::default(), &decision, "the reviewer sent it to Tandem");
}

#[test]
fn a_risky_decision_never_approves() {
    let mut decision = lgtm();
    decision["risky"] = json!(true);
    held(&Pr::default(), &decision, "the reviewer marked it risky");
}

#[test]
fn new_commits_since_the_review_post_nothing() {
    let pr = Pr {
        head: "2222222222222222222222222222222222222222",
        ..Pr::default()
    };
    held(
        &pr,
        &lgtm(),
        "new commits since the review (1111111 -> 2222222)",
    );
}

#[test]
fn a_pr_that_closed_or_drafted_or_got_changes_requested_since_posts_nothing() {
    for (pr, why) in [
        (
            Pr {
                state: "MERGED",
                ..Pr::default()
            },
            "merged",
        ),
        (
            Pr {
                draft: true,
                ..Pr::default()
            },
            "draft",
        ),
        (
            Pr {
                reviews: vec![("alice", false, "CHANGES_REQUESTED", HEAD)],
                ..Pr::default()
            },
            "changes requested by @alice",
        ),
    ] {
        held(&pr, &lgtm(), why);
    }
}

#[test]
fn your_own_pr_is_never_approved() {
    let pr = Pr {
        own: true,
        ..Pr::default()
    };
    held(&pr, &lgtm(), "it is your own PR");
}

#[test]
fn a_rerun_posts_no_second_approval() {
    let mut rig = rig();
    let out = approve(&mut rig, &lgtm());
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        posted(&rig)
            .iter()
            .filter(|a| *a == "event=APPROVE")
            .count(),
        1
    );

    // GitHub now has that approval; the same decision runs again.
    Pr {
        reviews: vec![("me", false, "APPROVED", HEAD)],
        ..Pr::default()
    }
    .serve(&rig);
    let again = approve(&mut rig, &lgtm());
    assert!(again.ok, "{}{}", again.stdout, again.stderr);
    assert!(again
        .stdout
        .contains("you already approved 1111111; nothing to post"));
    assert_eq!(
        posted(&rig)
            .iter()
            .filter(|a| *a == "event=APPROVE")
            .count(),
        1
    );
}

#[test]
fn an_approval_of_an_older_commit_does_not_count() {
    let pr = Pr {
        reviews: vec![("me", false, "APPROVED", OLD)],
        ..Pr::default()
    };
    let (rig, out) = run(&pr, &lgtm());
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(log(&rig, "post.log").is_some());
}

#[test]
fn a_failing_check_must_have_been_judged() {
    let pr = Pr {
        checks: vec![("flaky e2e", "FAILURE"), ("build", "SUCCESS")],
        ..Pr::default()
    };
    held(
        &pr,
        &lgtm(),
        "check 'flaky e2e' failed and the review did not judge it",
    );

    let mut decision = lgtm();
    decision["action"] = json!("approve_with_notes");
    decision["notes"] = json!(["CI: flaky e2e is failing, unrelated to this change"]);
    let (rig, out) = run(&pr, &decision);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(log(&rig, "post.log").is_some());
}

#[test]
fn dry_run_records_the_approval_and_posts_nothing() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_DRY_RUN", "true");
    let out = approve(&mut rig, &lgtm());
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(log(&rig, "post.log"), None);
    let would: Value =
        serde_json::from_str(&std::fs::read_to_string(out.data.join("would-post.json")).unwrap())
            .unwrap();
    assert_eq!(
        would,
        json!({"repo": "acme/widgets", "number": 12, "event": "APPROVE",
               "commit_id": HEAD, "body": "LGTM"})
    );
    assert!(out
        .stdout
        .contains("dry run: would approve acme/widgets#12"));
}

#[test]
fn a_bad_decision_stops_the_step() {
    let mut no_sha = lgtm();
    no_sha["head_sha"] = json!("abc");
    let mut other_pr = lgtm();
    other_pr["pr"] = json!("acme/gears#3");
    let mut unknown = lgtm();
    unknown["action"] = json!("merge");
    for (decision, why) in [
        (no_sha, "no 40-hex head_sha"),
        (other_pr, "is about acme/gears#3"),
        (unknown, "action 'merge'"),
        (json!([1]), "not a JSON object"),
    ] {
        let (rig, out) = run(&Pr::default(), &decision);
        assert_eq!(out.code, Some(1), "{why}: {}", out.stdout);
        assert!(out.notify.unwrap_or_default().contains(why), "{why}");
        assert_eq!(log(&rig, "post.log"), None);
    }
}

#[test]
fn the_prompt_carries_the_decision_rules() {
    let prompt =
        std::fs::read_to_string(examples().join("pr-review/prompts/pr-reviewer.md")).unwrap();
    for want in [
        "decision.json",
        "`approve`",
        "`approve_with_notes`",
        "`tandem`",
        "Approved, but please address:",
        "Merge after #192",
        "Resolved and\noutdated threads are done",
        "risky: true",
        "your own PR",
        "beagle agent run pr-review/pr-approve --parent <run id>",
        "\"head_sha\"",
    ] {
        assert!(prompt.contains(want), "the prompt is missing {want:?}");
    }
}
