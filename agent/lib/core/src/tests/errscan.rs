use std::path::Path;

use chrono::Duration;

use super::*;
use crate::types::Trigger;

fn temp_store(tag: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("agent-core-errscan-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let store = Store::open(&dir.join("state.db")).unwrap();
    (store, dir)
}

/// A finished run of `agent`, under `parent`, that logged `lines`.
fn run(store: &Store, agent: &str, parent: Option<&str>, state: RunState, lines: &[&str]) -> Run {
    let run = store
        .create_pending_run("p", agent, Trigger::Manual, parent, None, None)
        .unwrap();
    store
        .mark_running(&run.id, "s", Path::new("/nonexistent.log"), Path::new("/"))
        .unwrap();
    for line in lines {
        store.insert_event(&run.id, "raw", Some(line)).unwrap();
    }
    store.finish_run(&run.id, state, Some(1)).unwrap();
    run
}

fn window() -> (DateTime<Utc>, DateTime<Utc>) {
    (
        Utc::now() - Duration::hours(1),
        Utc::now() + Duration::minutes(1),
    )
}

#[test]
fn the_same_failure_in_the_same_step_is_one_group_with_a_count() {
    let (store, dir) = temp_store("dedupe");
    let gate = run(&store, "gate", None, RunState::Succeeded, &[]);
    for n in [3, 7, 12] {
        run(
            &store,
            "step",
            Some(&gate.id),
            RunState::Failed,
            &[&format!(
                "ERROR step: PR #{n} failed after {n}s (run step-20261027{n:06}-ab12cd34)"
            )],
        );
    }
    run(
        &store,
        "step",
        Some(&gate.id),
        RunState::Failed,
        &["ERROR step: something else"],
    );

    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    assert_eq!(groups.len(), 2);
    let repeated = groups.iter().find(|g| g.count == 3).unwrap();
    assert_eq!(repeated.step, "p/step");
    assert_eq!(repeated.job, "p/gate");
    assert_eq!(repeated.kind, ErrorKind::Failed);
    assert_eq!(repeated.runs.len(), 3);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_error_line_in_a_run_that_carried_on_still_counts() {
    let (store, dir) = temp_store("logged");
    run(
        &store,
        "gate",
        None,
        RunState::Succeeded,
        &[
            "INFO gate: fine",
            "ERROR gate: cluster-a: cannot authenticate",
            "ERROR gate: cluster-b: cannot authenticate",
            "OK gate: done",
        ],
    );
    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].kind, ErrorKind::Logged);
    assert_eq!(
        groups[0].message,
        "gate: cluster-a: cannot authenticate | gate: cluster-b: cannot authenticate"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn killed_runs_and_runs_outside_the_window_are_not_errors() {
    let (store, dir) = temp_store("skip");
    run(&store, "a", None, RunState::Killed, &[]);
    run(&store, "b", None, RunState::Failed, &["ERROR b: old"]);
    // A window that ended before these runs finished.
    let groups = scan(
        &store,
        Utc::now() - Duration::hours(3),
        Utc::now() - Duration::hours(2),
        &dir.join("data"),
    )
    .unwrap();
    assert!(groups.is_empty());
    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].step, "p/b");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failure_with_no_error_line_falls_back_to_the_runner_result_then_the_exit() {
    let (store, dir) = temp_store("reason");
    let r = run(&store, "claude-step", None, RunState::Failed, &[]);
    store
        .insert_event(
            &r.id,
            "result",
            Some(r#"{"is_error":true,"result":"permission denied: Write"}"#),
        )
        .unwrap();
    run(&store, "quiet", None, RunState::TimedOut, &[]);

    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    let claude = groups.iter().find(|g| g.step == "p/claude-step").unwrap();
    assert_eq!(claude.message, "permission denied: Write");
    let quiet = groups.iter().find(|g| g.step == "p/quiet").unwrap();
    assert_eq!(quiet.kind, ErrorKind::TimedOut);
    assert!(quiet.message.starts_with("timed out"));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn signatures_mask_what_changes_between_occurrences() {
    assert_eq!(
        signature("pr-check-20261026185858-6aae724e: PR #2307 took 12.5s"),
        signature("pr-check-20261027101010-ffffffff: PR #806 took 3.0s")
    );
    assert_ne!(
        signature("cannot authenticate"),
        signature("cannot find context")
    );
    assert_eq!(signature("waited 30s, then 600s"), "waited <id>, then <id>");
}

#[test]
fn a_group_names_its_job_purpose_and_step_manifest() {
    let (mut store, dir) = temp_store("specs");
    let spec = |name: &str| -> crate::types::AgentSpec {
        serde_json::from_str(&format!(
            r#"{{"project":"p","name":"{name}","runner":"script","workdir":"/w",
                "source":"/m/{name}.yaml","purpose":"/m/jobs/{name}/job-purpose.md"}}"#
        ))
        .unwrap()
    };
    store
        .reconcile_agents(&[spec("gate"), spec("step")])
        .unwrap();
    let gate = run(&store, "gate", None, RunState::Succeeded, &[]);
    run(
        &store,
        "step",
        Some(&gate.id),
        RunState::Failed,
        &["ERROR step: broke"],
    );
    // Still queued: not finished, so not an error yet.
    store
        .create_pending_run("p", "step", Trigger::Manual, None, None, None)
        .unwrap();

    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(
        groups[0].purpose.as_deref(),
        Some(Path::new("/m/jobs/gate/job-purpose.md"))
    );
    assert_eq!(
        groups[0].manifest.as_deref(),
        Some(Path::new("/m/step.yaml"))
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A failed run that logged no ERROR line, ended with `exit`, and carried
/// these extra events.
fn quiet_failure(store: &Store, agent: &str, exit: Option<i32>, events: &[(&str, Option<&str>)]) {
    let r = store
        .create_pending_run("p", agent, Trigger::Manual, None, None, None)
        .unwrap();
    for (kind, payload) in events {
        store.insert_event(&r.id, kind, *payload).unwrap();
    }
    store.finish_run(&r.id, RunState::Failed, exit).unwrap();
}

fn message_of(groups: &[ErrorGroup], step: &str) -> String {
    let group = groups.iter().find(|g| g.step == step).unwrap();
    group.message.clone()
}

#[test]
fn the_reason_falls_back_through_result_subtype_exit_code_and_nothing() {
    let (store, dir) = temp_store("fallbacks");
    let ok_result = r#"{"is_error":false,"result":"fine"}"#;
    quiet_failure(
        &store,
        "exit",
        Some(2),
        &[
            ("raw", None),
            ("assistant", Some("{}")),
            ("result", Some(ok_result)),
        ],
    );
    quiet_failure(&store, "none", None, &[]);
    let subtype = r#"{"is_error":true,"subtype":"error_max_turns"}"#;
    quiet_failure(&store, "subtype", None, &[("result", Some(subtype))]);
    quiet_failure(
        &store,
        "bare",
        None,
        &[("result", Some(r#"{"is_error":true}"#))],
    );

    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    assert_eq!(
        message_of(&groups, "p/exit"),
        "exited 2 (no ERROR line logged)"
    );
    assert_eq!(
        message_of(&groups, "p/none"),
        "failed (no ERROR line logged)"
    );
    assert_eq!(message_of(&groups, "p/subtype"), "error_max_turns");
    assert_eq!(message_of(&groups, "p/bare"), "runner reported an error");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_long_error_line_is_clipped() {
    let (store, dir) = temp_store("clip");
    let long = format!("ERROR {}", "x".repeat(700));
    run(&store, "loud", None, RunState::Failed, &[&long]);
    let (since, now) = window();
    let groups = scan(&store, since, now, &dir.join("data")).unwrap();
    assert_eq!(groups[0].message.chars().count(), 601);
    assert!(groups[0].message.ends_with('…'));
    let _ = std::fs::remove_dir_all(dir);
}
