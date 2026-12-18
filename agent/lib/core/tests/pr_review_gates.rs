//! The pr-review gate's round-2 checks against a fake `gh`: which PRs it
//! skips before any review, the facts it hands the reviewer (threads, bots,
//! CI, mergeability, stacked base), and the review guides it picks.

#![allow(clippy::unwrap_used)]

mod common;

use common::pr_review::{gate, log, queue, rig, Pr, Thread, HEAD, OLD};
use common::Rig;

/// Runs the gate on acme/widgets#12 serving `pr`.
fn gate_on(pr: &Pr) -> (Rig, common::Outcome) {
    let mut rig = rig();
    pr.serve(&rig);
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    (rig, out)
}

/// The gate skipped the PR for `why`: nothing queued, no reviewer.
fn skipped(pr: &Pr, why: &str) {
    let (rig, out) = gate_on(pr);
    assert!(
        out.stdout
            .contains(&format!("skipping acme/widgets#12: {why}")),
        "{}",
        out.stdout
    );
    assert_eq!(log(&rig, "add.log"), None, "a skipped PR is not queued");
    assert_eq!(log(&rig, "ctl.log"), None, "a skipped PR gets no reviewer");
    assert!(out.notify.unwrap_or_default().contains(why));
}

/// The gate kept the PR: a reviewer started. Returns its facts.md.
fn reviewed(pr: &Pr) -> String {
    let (rig, out) = gate_on(pr);
    let ctl = log(&rig, "ctl.log").unwrap_or_default();
    assert!(ctl.contains("pr-review/pr-reviewer"), "{}", out.stdout);
    std::fs::read_to_string(out.data.join("review-1/facts.md")).unwrap()
}

#[test]
fn drafts_merged_and_closed_prs_are_skipped() {
    skipped(
        &Pr {
            draft: true,
            ..Pr::default()
        },
        "draft",
    );
    skipped(
        &Pr {
            state: "MERGED",
            ..Pr::default()
        },
        "merged",
    );
    skipped(
        &Pr {
            state: "CLOSED",
            ..Pr::default()
        },
        "closed",
    );
}

#[test]
fn a_persons_open_changes_requested_skips_the_pr() {
    skipped(
        &Pr {
            reviews: vec![
                ("alice", false, "CHANGES_REQUESTED", OLD),
                // A later comment does not clear it.
                ("alice", false, "COMMENTED", HEAD),
            ],
            ..Pr::default()
        },
        "changes requested by @alice",
    );
}

#[test]
fn a_bots_changes_requested_or_a_cleared_one_does_not_skip() {
    reviewed(&Pr {
        reviews: vec![("bugbot", true, "CHANGES_REQUESTED", HEAD)],
        ..Pr::default()
    });
    reviewed(&Pr {
        reviews: vec![
            ("alice", false, "CHANGES_REQUESTED", OLD),
            ("alice", false, "APPROVED", HEAD),
        ],
        ..Pr::default()
    });
}

#[test]
fn a_pr_you_already_approved_is_skipped_until_new_commits() {
    skipped(
        &Pr {
            reviews: vec![("me", false, "APPROVED", HEAD)],
            ..Pr::default()
        },
        "you already approved 1111111 and nothing was pushed since",
    );
    let facts = reviewed(&Pr {
        reviews: vec![("me", false, "APPROVED", OLD)],
        ..Pr::default()
    });
    assert!(
        facts.contains("@me (person): APPROVED at 0000000"),
        "{facts}"
    );
}

#[test]
fn approved_by_someone_else_is_reviewed_as_usual() {
    let facts = reviewed(&Pr {
        reviews: vec![("carol", false, "APPROVED", HEAD)],
        ..Pr::default()
    });
    assert!(facts.contains("@carol (person): APPROVED"), "{facts}");
}

#[test]
fn your_own_pr_is_reviewed_and_the_facts_say_so() {
    let facts = reviewed(&Pr {
        own: true,
        ..Pr::default()
    });
    assert!(facts.contains("your own PR: yes"), "{facts}");
}

#[test]
fn the_facts_split_open_threads_from_resolved_and_outdated_ones() {
    let thread = |resolved, outdated, author, bot, body| Thread {
        resolved,
        outdated,
        path: "src/lib.rs",
        author,
        bot,
        body,
    };
    let facts = reviewed(&Pr {
        threads: vec![
            thread(false, false, "bugbot", true, "unchecked unwrap"),
            thread(false, false, "alice", false, "rename this"),
            thread(true, false, "alice", false, "typo"),
            thread(false, true, "bugbot", true, "old line"),
        ],
        checks: vec![("lint", "FAILURE"), ("e2e", ""), ("build", "SUCCESS")],
        mergeable: "CONFLICTING",
        base: "feature-base",
        stacked_on: Some(192),
        ..Pr::default()
    });
    let (open, done) = facts.split_once("## Resolved or outdated").unwrap();
    assert!(
        open.contains("- @bugbot (bot): unchecked unwrap"),
        "{facts}"
    );
    assert!(open.contains("- @alice (person): rename this"), "{facts}");
    assert!(
        !open.contains("typo") && !open.contains("old line"),
        "{facts}"
    );
    assert!(
        done.contains("resolved") && done.contains("outdated"),
        "{facts}"
    );
    for want in [
        "failing: lint",
        "pending: e2e",
        "mergeable: CONFLICTING",
        "STACKED on #192",
        format!("head sha: {HEAD}").as_str(),
    ] {
        assert!(facts.contains(want), "missing {want:?} in {facts}");
    }
}

#[test]
fn a_drained_pr_that_should_be_skipped_is_failed_in_tandem() {
    let mut rig = rig();
    Pr {
        number: 3,
        draft: true,
        ..Pr::default()
    }
    .serve_as_number(&rig);
    queue(&rig, &["acme/gears#3", "acme/widgets#12"]);
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        log(&rig, "fail.log").as_deref(),
        Some("--run run-1 --error skipped: draft\n")
    );
    let ctl = log(&rig, "ctl.log").unwrap();
    assert_eq!(ctl.lines().count(), 1, "{ctl}");
    assert!(ctl.contains("--param pr=acme/widgets#12"), "{ctl}");
}

#[test]
fn dry_run_is_passed_down_to_the_reviewer() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    rig.set("AGENTD_PARAM_DRY_RUN", "true");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(log(&rig, "ctl.log")
        .unwrap()
        .contains("--param dry_run=true"));

    rig.set("AGENTD_PARAM_DRY_RUN", "maybe");
    let out = gate(&mut rig);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("dry_run must be true or false"));
}

#[test]
fn github_that_cannot_be_read_stops_the_gate() {
    let mut rig = rig();
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    rig.set("GH_DOWN", "1");
    let out = gate(&mut rig);
    assert_eq!(out.code, Some(1), "{}{}", out.stdout, out.stderr);
    assert!(out
        .notify
        .unwrap_or_default()
        .contains("could not read acme/widgets#12 from GitHub"));
    assert_eq!(log(&rig, "add.log"), None);
}

/// Writes a guide into `~/guides`.
fn guide(rig: &Rig, name: &str, body: &str) {
    let dir = rig.path().join("guides");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), body).unwrap();
}

#[test]
fn guides_matching_the_repo_and_changed_files_go_to_the_reviewer() {
    let mut rig = rig();
    Pr {
        files: vec!["main.tf", ".github/workflows/ci.yml"],
        ..Pr::default()
    }
    .serve(&rig);
    let sample =
        std::fs::read_to_string(common::examples().join("pr-review/guides/terraform.sample.md"))
            .unwrap();
    guide(&rig, "terraform.md", &sample);
    guide(
        &rig,
        "workflows.md",
        "---\nrepos:\n  - acme/*\nfiles: [\".github/workflows/**\"]\n---\nCheck pinned actions.\n",
    );
    guide(
        &rig,
        "other-repo.md",
        "+++\nrepos = [\"acme/infra\"]\n+++\nNot this one.\n",
    );
    guide(
        &rig,
        "python.md",
        "+++\nfiles = [\"**/*.py\"]\n+++\nNot this one.\n",
    );
    guide(&rig, "everywhere.md", "No frontmatter: every PR.\n");
    rig.set(
        "PR_REVIEW_GUIDES",
        rig.path().join("guides").display().to_string(),
    );
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    let out = gate(&mut rig);
    assert!(out.ok, "{}{}", out.stdout, out.stderr);

    let dir = out.data.join("review-1");
    let facts = std::fs::read_to_string(dir.join("facts.md")).unwrap();
    let listed = facts.split("## Review guides for this PR").nth(1).unwrap();
    for name in ["terraform.md", "workflows.md", "everywhere.md"] {
        let copy = dir.join("guides").join(name);
        assert!(copy.is_file(), "{name} was not copied");
        assert!(listed.contains(&copy.display().to_string()), "{facts}");
    }
    for name in ["other-repo.md", "python.md"] {
        assert!(!listed.contains(name), "{name} matched: {facts}");
    }
}

#[test]
fn without_a_guides_dir_the_facts_say_none_matched() {
    let facts = reviewed(&Pr::default());
    assert!(facts.contains("(none matched in"), "{facts}");
    assert!(facts.contains(".config/beagle/pr-review/guides"), "{facts}");
}
