//! Tests for the sandbox's push records: kinds, text, dedupe and the
//! scrubbing of what the agent wrote, against a temp spool.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use beagle_utils::events::{self, Record};
use time::macros::datetime;

use super::*;

const RUN: Run<'static> = Run {
    id: "fix-retry-3f9a",
    attempt: 2,
    plan_title: "Retry the uploader with backoff",
    repo: Some("acme/widgets"),
};

fn stopped(reason: StopReason, summary: Option<&str>) -> Option<Record> {
    let event = Event::Stopped {
        reason,
        summary,
        prs: &[101, 102],
    };
    record(&RUN, event, datetime!(2026-12-10 15:00:00.5 UTC))
}

fn spool(dir: &Path) -> Vec<Record> {
    std::fs::read_to_string(events::spool(dir, TOOL))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn the_catalog_has_started_off_and_the_rest_on() {
    let kinds: Vec<(&str, bool, bool)> = CATALOG
        .iter()
        .map(|k| (k.kind, k.default, k.sound))
        .collect();
    assert_eq!(
        kinds,
        [
            (BLOCKED, true, true),
            (DONE, true, false),
            (FAILED, true, true),
            (STARTED, false, false),
        ]
    );
}

#[test]
fn a_blocked_stop_names_the_reason_and_the_next_step() {
    let r = stopped(StopReason::BlockedAuth, Some("AWS SSO session expired.")).unwrap();
    assert_eq!(r.tool, "sandbox");
    assert_eq!(r.kind, "blocked");
    assert_eq!(r.title, "Sandbox · blocked");
    assert_eq!(r.subtitle, "fix-retry-3f9a");
    assert_eq!(
        r.body,
        "Needs a login: AWS SSO session expired.\nNext: sign in again \
         (`beagle sandbox auth status`), then `beagle sandbox resume fix-retry-3f9a`."
    );
    assert_eq!(r.link, "beagle://sandbox/fix-retry-3f9a");
    assert_eq!(r.project, "fix-retry-3f9a");
    assert_eq!(r.project_title, "Retry the uploader with backoff");
    assert_eq!(r.task.as_deref(), Some("attempt-2"));
    assert_eq!(r.time, "2026-12-10T15:00:00Z");
    assert_eq!(r.v, events::VERSION);
}

#[test]
fn every_blocking_reason_is_blocked_and_limits_are_failed() {
    for reason in [
        StopReason::BlockedAuth,
        StopReason::CriticalCommand,
        StopReason::AgentBlocked,
        StopReason::NoProgress,
    ] {
        let r = stopped(reason, None).unwrap();
        assert_eq!(r.kind, BLOCKED, "{reason}");
        assert!(r.body.contains("\nNext: "), "{reason}: {}", r.body);
        assert!(!r.body.contains(": ."), "{reason}: {}", r.body);
    }
    for reason in [StopReason::Budget, StopReason::Timeout] {
        let r = stopped(reason, None).unwrap();
        assert_eq!(r.kind, FAILED, "{reason}");
        assert_eq!(r.title, "Sandbox · failed");
    }
    assert_eq!(
        stopped(StopReason::Timeout, None).unwrap().body,
        "Hit its time limit.\nNext: raise the plan's Budget, then \
         `beagle sandbox resume fix-retry-3f9a`."
    );
}

#[test]
fn killed_sends_nothing() {
    assert!(stopped(StopReason::Killed, Some("stopped by hand")).is_none());
}

#[test]
fn done_names_the_plan_the_draft_prs_and_the_first_one() {
    let r = stopped(StopReason::Done, None).unwrap();
    assert_eq!(r.kind, DONE);
    assert_eq!(r.title, "Sandbox · done");
    assert_eq!(
        r.body,
        "Retry the uploader with backoff\n2 draft PRs.\nhttps://github.com/acme/widgets/pull/101"
    );

    let one = Event::Stopped {
        reason: StopReason::Done,
        summary: None,
        prs: &[7],
    };
    let unknown_repo = Run { repo: None, ..RUN };
    let r = record(&unknown_repo, one, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert_eq!(r.body, "Retry the uploader with backoff\n1 draft PR.");

    let bad_repo = Run {
        repo: Some("acme/widgets/../x y"),
        ..RUN
    };
    let r = record(&bad_repo, one, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert!(!r.body.contains("https://"), "{}", r.body);
}

#[test]
fn started_and_crashed() {
    let r = record(&RUN, Event::Started, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert_eq!(r.kind, STARTED);
    assert_eq!(r.title, "Sandbox · started");
    assert_eq!(r.body, "Retry the uploader with backoff\nAttempt 2.");

    let r = record(
        &RUN,
        Event::Crashed {
            summary: Some("podman exited 125"),
        },
        datetime!(2026-12-10 15:00 UTC),
    )
    .unwrap();
    assert_eq!(r.kind, FAILED);
    assert!(
        r.body
            .starts_with("The runner crashed: podman exited 125.\nNext: "),
        "{}",
        r.body
    );
}

#[test]
fn an_empty_plan_title_falls_back_to_the_id() {
    let run = Run {
        plan_title: "  ",
        ..RUN
    };
    let r = record(&run, Event::Started, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert_eq!(r.project_title, "fix-retry-3f9a");
}

#[test]
fn a_plan_name_title_is_not_taken_for_a_credential() {
    let run = Run {
        plan_title: "sandbox-pilot-sandbox-pilot-2026121419",
        ..RUN
    };
    let r = record(&run, Event::Started, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert_eq!(r.project_title, "sandbox-pilot-sandbox-pilot-2026121419");
}

#[test]
fn bodies_never_carry_tokens() {
    // Fakes, split so no scanner mistakes the source for a leak.
    let secrets = [
        ["gh", "s_16C7e42F292c6912E7710c838347Ae178B4a"].concat(),
        ["github", "_pat_11ABCDEFG0123456789_abcdefghijklmnop"].concat(),
        ["sk", "-ant-oat01-abcdefghijklmnopqrstuvwxyz0123456789"].concat(),
        ["AK", "IAIOSFODNN7EXAMPLE"].concat(),
        ["ey", "JhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl"].concat(),
        ["wJalrXUtnFEMI", "/K7MDENG/bPxRfiCYEXAMPLEKEY"].concat(),
    ];
    for secret in secrets {
        let summary = format!("push failed with {secret} on remote");
        let r = stopped(StopReason::BlockedAuth, Some(&summary)).unwrap();
        assert!(!r.body.contains(&secret), "{}", r.body);
        assert!(r.body.contains("[redacted]"), "{}", r.body);
    }
    assert_eq!(
        scrub("curl -H Authorization: Bearer abc.def", 200),
        "curl -H Authorization: Bearer [redacted]"
    );
    assert_eq!(
        scrub("GH_TOKEN=abc123 gh pr list", 200),
        "GH_TOKEN=[redacted] gh pr list"
    );
    assert_eq!(scrub("password: hunter2", 200), "password: hunter2");
    assert_eq!(scrub("password:hunter2", 200), "password=[redacted]");
}

#[test]
fn scrub_keeps_lines_plain_and_short() {
    assert_eq!(
        scrub("\u{1b}[31merror\u{1b}[0m:\n  cannot\tread", 200),
        "error: cannot read"
    );
    assert_eq!(
        scrub(
            "cannot open /work/services/uploader/src/retry/backoff/policy.rs here",
            200
        ),
        "cannot open …/backoff/policy.rs here"
    );
    let long = "word ".repeat(100);
    let cut = scrub(&long, 20);
    assert_eq!(cut.chars().count(), 20);
    assert!(cut.ends_with('…'));
    // Ordinary words, short ids and versions stay.
    assert_eq!(
        scrub(
            "Claude token expired for beagle-sandbox:0.1.0 (exit 10)",
            200
        ),
        "Claude token expired for beagle-sandbox:0.1.0 (exit 10)"
    );
}

#[test]
fn a_long_summary_is_cut() {
    let long = "blocked ".repeat(50);
    let r = stopped(StopReason::AgentBlocked, Some(&long)).unwrap();
    let first = r.body.lines().next().unwrap();
    assert!(first.chars().count() < MAX_SUMMARY_CHARS + 40, "{first}");
    assert!(first.contains('…'), "{first}");
}

#[test]
fn each_kind_is_written_once_per_attempt() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let blocked = stopped(StopReason::AgentBlocked, Some("unclear plan")).unwrap();
    assert!(append_once(dir, &blocked).unwrap());
    // The runner stopping twice (a retry of step 4) doesn't push twice.
    let again = stopped(StopReason::NoProgress, None).unwrap();
    assert!(!append_once(dir, &again).unwrap());
    // Another kind on the same attempt, and the same kind on the next one, do.
    let started = record(&RUN, Event::Started, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert!(append_once(dir, &started).unwrap());
    let next = Run { attempt: 3, ..RUN };
    let resumed = record(
        &next,
        Event::Stopped {
            reason: StopReason::AgentBlocked,
            summary: None,
            prs: &[],
        },
        datetime!(2026-12-10 16:00 UTC),
    )
    .unwrap();
    assert!(append_once(dir, &resumed).unwrap());
    // Another sandbox is its own run.
    let other = Run {
        id: "other-1a2b",
        ..RUN
    };
    let r = record(&other, Event::Started, datetime!(2026-12-10 15:00 UTC)).unwrap();
    assert!(append_once(dir, &r).unwrap());

    let kinds: Vec<(String, String, Option<String>)> = spool(dir)
        .into_iter()
        .map(|r| (r.project, r.kind, r.task))
        .collect();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
}

#[test]
fn a_record_in_the_rotated_spool_counts_too() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let done = stopped(StopReason::Done, None).unwrap();
    events::append(dir, &done).unwrap();
    let spool_path = events::spool(dir, TOOL);
    std::fs::rename(&spool_path, events::rotated(&spool_path)).unwrap();
    assert!(!append_once(dir, &done).unwrap());
    assert!(!spool_path.exists());
}

#[test]
fn emit_without_a_dir_writes_nothing_and_with_one_writes_once() {
    let tmp = tempfile::tempdir().unwrap();
    let r = stopped(StopReason::Budget, None).unwrap();
    emit(None, &r);
    emit(Some(tmp.path()), &r);
    emit(Some(tmp.path()), &r);
    let written = spool(tmp.path());
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].kind, FAILED);
}
