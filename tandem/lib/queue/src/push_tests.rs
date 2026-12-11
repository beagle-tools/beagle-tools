//! Tests for `push`: the record the review queue writes for each outcome.
// Tests panic on a broken fixture; that is the failure mode we want.
#![allow(clippy::unwrap_used)]

use chrono::TimeZone;

use super::*;

const REVIEW: Review<'static> = Review {
    repo: "acme/widgets",
    number: 12,
    run_id: "run-1",
    agent: "claude",
};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 3, 5).unwrap() + chrono::Duration::milliseconds(250)
}

fn ready(verdict: &str, comments: usize) -> Record {
    record(REVIEW, Outcome::Ready { verdict, comments }, now())
}

#[test]
fn the_catalog_has_every_kind_on_and_quiet() {
    let kinds: Vec<_> = CATALOG
        .iter()
        .map(|k| (k.kind, k.label, k.default, k.sound))
        .collect();
    assert_eq!(
        kinds,
        [
            ("review_ready", "A review is ready", true, false),
            ("review_lgtm", "A review says LGTM", true, false),
            ("review_failed", "A review failed", true, false),
        ]
    );
}

#[test]
fn a_ready_review_names_the_pr_and_carries_the_verdict_and_comment_count() {
    let r = ready("Mergeable with suggestions", 3);
    assert_eq!(
        (r.tool.as_str(), r.kind.as_str()),
        ("tandem", "review_ready")
    );
    assert_eq!(r.v, events::VERSION);
    assert_eq!(r.time, "2026-01-01T00:03:05Z");
    assert_eq!(r.project, "acme/widgets#12");
    assert_eq!(r.project_title, "acme/widgets#12");
    assert_eq!(r.task.as_deref(), Some("run-1"));
    assert_eq!(r.task_title.as_deref(), Some("claude"));
    assert_eq!(r.title, "Tandem · acme/widgets#12");
    assert_eq!(r.subtitle, "✔ Review ready");
    assert_eq!(r.body, "Mergeable with suggestions · 3 comments");
    assert_eq!(r.link, "beagle://tandem/acme/widgets/12");
    assert!(r.rex.is_none());

    assert_eq!(ready("Mergeable", 1).body, "Mergeable · 1 comment");
    assert_eq!(ready(" ", 0).body, "0 comments");
}

#[test]
fn a_failed_review_carries_the_errors_first_line() {
    let failed = |error| record(REVIEW, Outcome::Failed { error }, now());
    let r = failed("\n  timed out after 30m  \nstack: …\n");
    assert_eq!(r.kind, "review_failed");
    assert_eq!(r.subtitle, "✖ Review failed");
    assert_eq!(r.body, "timed out after 30m");
    assert_eq!(r.title, "Tandem · acme/widgets#12");
    assert_eq!(failed(" \n ").body, "It stopped without saying why.");

    let long = "x".repeat(MAX_ERROR_CHARS + 10);
    let cut = failed(&long).body;
    assert_eq!(cut.chars().count(), MAX_ERROR_CHARS + 1);
    assert!(cut.ends_with('…'));
}

#[test]
fn a_run_without_an_agent_name_has_no_task_title() {
    let r = record(
        Review {
            agent: " ",
            ..REVIEW
        },
        Outcome::Failed { error: "x" },
        now(),
    );
    assert_eq!(r.task_title, None);
}

#[test]
fn emit_appends_one_line_to_the_tandem_spool_and_skips_without_a_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let r = ready("Mergeable", 2);
    emit(None, &r);
    assert!(!dir.exists());
    emit(Some(&dir), &r);
    let text = std::fs::read_to_string(events::spool(&dir, TOOL)).unwrap();
    let lines: Vec<Record> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines, [r]);
}

#[test]
fn an_lgtm_is_its_own_kind_with_a_short_body() {
    let lgtm = |comments| record(REVIEW, Outcome::Lgtm { comments }, now());
    let r = lgtm(0);
    assert_eq!(
        (r.kind.as_str(), r.subtitle.as_str()),
        ("review_lgtm", "✔ LGTM")
    );
    assert_eq!(r.body, "Mergeable · nothing to review");
    assert_eq!(r.title, "Tandem · acme/widgets#12");
    assert_eq!(r.link, "beagle://tandem/acme/widgets/12");
    assert_eq!(lgtm(1).body, "Mergeable · 1 info note");
    assert_eq!(lgtm(2).body, "Mergeable · 2 info notes");
}
