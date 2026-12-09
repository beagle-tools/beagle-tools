//! Tests for `push`: the record the RCA agent writes for each outcome.
#![allow(clippy::expect_used)] // panicking is the correct failure mode in tests

use time::macros::datetime;

use super::*;

const ID: &str = "2026-01-01-alpha";
const PR: &str = "https://github.com/acme/widgets/pull/7";

fn now() -> OffsetDateTime {
    datetime!(2026-01-01 00:03:05.250 UTC)
}

#[test]
fn the_catalog_has_both_kinds_on_with_sound_only_for_giving_up() {
    let kinds: Vec<_> = CATALOG
        .iter()
        .map(|k| (k.kind, k.default, k.sound))
        .collect();
    assert_eq!(
        kinds,
        [("fix_pr_opened", true, false), ("gave_up", true, true)]
    );
}

#[test]
fn an_opened_fix_pr_names_the_rca_and_carries_the_pr_url() {
    let outcome = Outcome::FixPrOpened { pr_url: PR };
    let r = record(ID, Some("Payments API OOM"), outcome, now());
    assert_eq!((r.tool.as_str(), r.kind.as_str()), ("rca", "fix_pr_opened"));
    assert_eq!(r.v, events::VERSION);
    assert_eq!(r.time, "2026-01-01T00:03:05Z");
    assert_eq!(r.project, ID);
    assert_eq!(r.project_title, "Payments API OOM");
    assert_eq!((r.task, r.task_title), (None, None));
    assert_eq!(r.title, "RCA · Payments API OOM");
    assert_eq!(r.subtitle, "✔ Fix PR opened");
    assert_eq!(r.body, PR);
    assert_eq!(r.link, format!("beagle://rca/{ID}"));
    assert!(r.rex.is_none());
}

#[test]
fn giving_up_says_how_many_attempts_and_the_last_error() {
    let outcome = Outcome::GaveUp {
        attempts: 3,
        error: "  claude made no commits\n",
    };
    let r = record(ID, Some("Payments API OOM"), outcome, now());
    assert_eq!(r.kind, "gave_up");
    assert_eq!(r.subtitle, "✖ Gave up after 3 attempts");
    assert_eq!(r.body, "claude made no commits");

    let once = record(
        ID,
        None,
        Outcome::GaveUp {
            attempts: 1,
            error: " ",
        },
        now(),
    );
    assert_eq!(once.subtitle, "✖ Gave up after 1 attempt");
    assert_eq!(once.body, "It stopped without saying why.");
}

#[test]
fn an_rca_without_a_title_is_named_by_its_id() {
    for title in [None, Some(""), Some("   ")] {
        let r = record(ID, title, Outcome::FixPrOpened { pr_url: PR }, now());
        assert_eq!(r.title, format!("RCA · {ID}"));
        assert_eq!(r.project_title, ID);
    }
}

#[test]
fn a_long_error_is_cut() {
    let long = "x".repeat(MAX_ERROR_CHARS + 10);
    let outcome = Outcome::GaveUp {
        attempts: 3,
        error: &long,
    };
    let r = record(ID, None, outcome, now());
    assert_eq!(r.body.chars().count(), MAX_ERROR_CHARS + 1);
    assert!(r.body.ends_with('…'));
}

#[test]
fn emit_appends_one_line_to_the_rca_spool_and_skips_without_a_dir() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("events");
    let r = record(ID, None, Outcome::FixPrOpened { pr_url: PR }, now());
    emit(None, &r);
    assert!(!dir.exists());
    emit(Some(&dir), &r);
    let text = std::fs::read_to_string(events::spool(&dir, TOOL)).expect("spool");
    let lines: Vec<Record> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("record"))
        .collect();
    assert_eq!(lines, [r]);
}
