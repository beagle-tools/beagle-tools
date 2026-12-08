// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::TimeZone as _;

use super::*;
use crate::types::Trigger;

const ID: &str = "triage-20260101000000-0a1b2c3d";

fn run(started: bool) -> Run {
    let at = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    Run {
        id: ID.to_owned(),
        project: "ops".to_owned(),
        agent: "triage".to_owned(),
        state: RunState::Running,
        trigger: Trigger::Cron,
        parent_run_id: None,
        params: Some(r#"{"token":"secret-param"}"#.to_owned()),
        tmux_session: None,
        log_path: None,
        workdir: None,
        model: None,
        created_at: at,
        started_at: started.then_some(at),
        finished_at: None,
        exit_code: None,
        cost_usd: None,
        num_turns: None,
        usage_json: None,
    }
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 3, 5).unwrap()
}

#[test]
fn only_failed_and_timed_out_runs_make_a_record() {
    for state in [
        RunState::Succeeded,
        RunState::Killed,
        RunState::Running,
        RunState::Pending,
    ] {
        assert!(
            record(&run(true), state, Some(0), None, now()).is_none(),
            "{state}"
        );
    }
    assert!(record(&run(true), RunState::Failed, Some(1), None, now()).is_some());
    assert!(record(&run(true), RunState::TimedOut, None, None, now()).is_some());
}

#[test]
fn a_failed_run_names_project_agent_run_and_exit_code_but_never_its_params() {
    let r = record(&run(true), RunState::Failed, Some(2), None, now()).unwrap();
    assert_eq!((r.tool.as_str(), r.kind.as_str()), ("agent", "run_failed"));
    assert_eq!(r.v, events::VERSION);
    assert_eq!(r.time, "2026-01-01T00:03:05Z");
    assert_eq!(r.project, "ops");
    assert_eq!(r.task.as_deref(), Some(ID));
    assert_eq!(r.task_title.as_deref(), Some("triage"));
    assert_eq!(r.title, "Agent · ops/triage");
    assert_eq!(r.subtitle, "✖ Failed after 3m");
    assert_eq!(r.body, "Exited with code 2.");
    assert_eq!(r.link, format!("beagle://agent/runs/{ID}"));
    assert!(!serde_json::to_string(&r).unwrap().contains("secret-param"));
}

#[test]
fn timeouts_never_started_runs_and_headlines_read_plainly() {
    let t = record(&run(true), RunState::TimedOut, None, None, now()).unwrap();
    assert_eq!(t.subtitle, "⏱ Timed out after 3m");
    assert_eq!(t.body, "Stopped at its time limit.");

    let never = record(&run(false), RunState::Failed, None, None, now()).unwrap();
    assert_eq!(never.subtitle, "✖ Failed to start");
    assert_eq!(never.body, "It never started; the run's log says why.");

    let gone = record(&run(true), RunState::Failed, None, None, now()).unwrap();
    assert_eq!(gone.body, "Its session ended without an exit code.");

    let said = record(
        &run(true),
        RunState::Failed,
        Some(1),
        Some("  auth failed: run the cloud login\n"),
        now(),
    )
    .unwrap();
    assert_eq!(said.body, "auth failed: run the cloud login");

    let long = "x".repeat(MAX_HEADLINE_CHARS + 10);
    let cut = record(&run(true), RunState::Failed, None, Some(&long), now()).unwrap();
    assert_eq!(cut.body.chars().count(), MAX_HEADLINE_CHARS + 1);
    assert!(cut.body.ends_with('…'));
}

#[test]
fn a_run_is_written_once_even_when_finalized_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("events");
    let first = record(&run(true), RunState::Failed, Some(1), None, now()).unwrap();
    assert!(append_once(&dir, &first).unwrap());
    // A daemon restart finalizing the same run again: a new record id, same run.
    let again = record(&run(true), RunState::TimedOut, None, None, now()).unwrap();
    assert!(!append_once(&dir, &again).unwrap());
    let mut other = run(true);
    other.id = "triage-20260101000500-ffffffff".to_owned();
    let next = record(&other, RunState::Failed, Some(1), None, now()).unwrap();
    assert!(append_once(&dir, &next).unwrap());

    let text = std::fs::read_to_string(events::spool(&dir, TOOL)).unwrap();
    let lines: Vec<Record> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], first);
    assert_eq!(lines[1], next);

    // Still once after the spool rotates.
    let spool = events::spool(&dir, TOOL);
    std::fs::rename(&spool, events::rotated(&spool)).unwrap();
    assert!(!append_once(&dir, &again).unwrap());
}
