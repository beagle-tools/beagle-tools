use std::path::PathBuf;

use agent_core::state::RunFilter;

use super::*;

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentd-sbx-finish-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_sandbox_exit_code_maps_to_a_state_and_a_reason() {
    let table = [
        (Some(0), RunState::Succeeded, "done"),
        (Some(1), RunState::Failed, "failed"),
        (Some(10), RunState::Failed, "blocked_auth"),
        (Some(11), RunState::Failed, "critical_command"),
        (Some(12), RunState::Failed, "budget"),
        (Some(13), RunState::TimedOut, "timeout"),
        (Some(14), RunState::Failed, "no_progress"),
        (Some(15), RunState::Failed, "agent_blocked"),
        (Some(16), RunState::Killed, "killed"),
        (Some(2), RunState::Failed, "exit 2"),
        (None, RunState::Failed, "no exit code"),
    ];
    for (code, state, reason) in table {
        let out = outcome(code);
        assert_eq!(
            (out.state, out.reason.as_str()),
            (state, reason),
            "exit {code:?}"
        );
        assert_ne!(out.next, "", "exit {code:?} has no next step");
    }
}

const STATE: &str = r#"{"id":"fix-3f9a","status":"stopped","round":4,"cost_usd":2.5,
  "stop_reason":"budget","detail":"spend limit $10 reached\nafter round 4",
  "stack":[{"name":"01-retry","branch":"sandbox/fix-3f9a/01-retry","number":7,
            "url":"https://github.com/acme/widgets/pull/7"}]}"#;

#[test]
fn state_json_gives_the_id_detail_spend_and_prs() {
    let r = Report::parse(STATE);
    assert_eq!(r.id.as_deref(), Some("fix-3f9a"));
    assert_eq!(
        r.detail.as_deref(),
        Some("spend limit $10 reached\nafter round 4")
    );
    assert_eq!(r.cost_usd, Some(2.5));
    assert_eq!(r.rounds, Some(4));
    assert_eq!(r.prs, vec!["https://github.com/acme/widgets/pull/7"]);
    assert_eq!(Report::parse("not json"), Report::default());
}

#[test]
fn a_stop_is_one_error_line_with_its_reason_and_what_to_do() {
    let report = Report::parse(STATE);
    let line = error_line(&outcome(Some(12)), &report, Some(12)).unwrap();
    assert_eq!(
        line,
        "ERROR sandbox: stopped budget (exit 12), run fix-3f9a: spend limit $10 reached after \
         round 4 — next: raise plan.budget in the manifest, then resume"
    );
    // errscan reads `ERROR ` lines; the reason leads, so groups split by it.
    assert!(line.starts_with("ERROR sandbox: stopped budget"));
    assert_eq!(error_line(&outcome(Some(0)), &report, Some(0)), None);
    let bare = error_line(&outcome(Some(15)), &Report::default(), Some(15)).unwrap();
    assert!(bare.starts_with("ERROR sandbox: stopped agent_blocked (exit 15) — next: "));
}

#[test]
fn headlines_say_done_with_prs_or_why_it_stopped() {
    let report = Report::parse(STATE);
    assert_eq!(
        headline(&outcome(Some(0)), &report),
        "Sandbox done: 1 draft PR"
    );
    assert_eq!(
        headline(&outcome(Some(12)), &report),
        "Sandbox stopped budget: spend limit $10 reached after round 4"
    );
    assert!(headline(&outcome(Some(10)), &Report::default())
        .starts_with("Sandbox stopped blocked_auth: fix the credential"));
}

fn setup(tag: &str, exit: i32) -> (PathBuf, Store, Run, PathBuf) {
    let dir = temp(tag);
    let store = Store::open(&dir.join("state.db")).unwrap();
    let params = Some(r#"{"ticket":"ABC-1"}"#);
    let run = store
        .create_pending_run("acme", "fix", Trigger::Manual, None, params, None)
        .unwrap();
    let folder = dir.join("sandbox/fix-3f9a");
    std::fs::create_dir_all(&folder).unwrap();
    let state = STATE.replace(
        "\"budget\"",
        if exit == 0 { "\"done\"" } else { "\"budget\"" },
    );
    std::fs::write(folder.join("state.json"), state).unwrap();
    let data = dir.join("data").join(&run.id);
    super::super::link(&data, "fix-3f9a", &folder).unwrap();
    (dir, store, run, data)
}

fn spec_with_triggers() -> AgentSpec {
    let mut spec: AgentSpec = serde_json::from_str(
        r#"{"project":"acme","name":"fix","runner":"sandbox","workdir":"/tmp"}"#,
    )
    .unwrap();
    spec.triggers = vec!["report".to_owned()];
    spec
}

#[test]
fn a_stopped_run_fails_with_its_reason_and_triggers_nothing() {
    let (_dir, store, run, data) = setup("stopped", 12);
    let spec = spec_with_triggers();
    let state = finish(&store, Some(&spec), &run, &data, Some(12));
    assert_eq!(state, RunState::Failed);

    let events = store.events_after(&run.id, 0, 50).unwrap();
    let errors: Vec<&str> = events
        .iter()
        .filter(|e| e.kind == "raw")
        .filter_map(|e| e.payload.as_deref())
        .filter(|p| p.starts_with("ERROR "))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("stopped budget"));

    let got = store.get_run(&run.id).unwrap().unwrap();
    assert_eq!(got.cost_usd, Some(2.5));
    assert_eq!(got.num_turns, Some(4));
    let notify = std::fs::read_to_string(data.join("notify.txt")).unwrap();
    assert!(notify.starts_with("Sandbox stopped budget"), "{notify}");
    let result = std::fs::read_to_string(data.join("result.md")).unwrap();
    assert!(result.contains("# Sandbox run: budget"), "{result}");
    assert!(result.contains("pull/7"), "{result}");
    assert_eq!(store.child_runs(&run.id).unwrap().len(), 0);
}

#[test]
fn a_done_run_succeeds_and_queues_its_triggers_with_its_params() {
    let (_dir, store, run, data) = setup("done", 0);
    // A headline the step wrote itself is kept.
    std::fs::write(data.join("notify.txt"), "custom").unwrap();
    let state = finish(&store, Some(&spec_with_triggers()), &run, &data, Some(0));
    assert_eq!(state, RunState::Succeeded);
    assert_eq!(
        std::fs::read_to_string(data.join("notify.txt")).unwrap(),
        "custom"
    );

    let children = store.child_runs(&run.id).unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].agent, "report");
    assert_eq!(children[0].params.as_deref(), Some(r#"{"ticket":"ABC-1"}"#));
    assert_eq!(children[0].state, RunState::Pending);

    let all = store.list_runs(&RunFilter::default()).unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn killed_and_timed_out_sandboxes_keep_their_own_states() {
    let (_dir, store, run, data) = setup("killed", 16);
    assert_eq!(
        finish(&store, None, &run, &data, Some(16)),
        RunState::Killed
    );
    let (_dir, store, run, data) = setup("timeout", 13);
    assert_eq!(
        finish(&store, None, &run, &data, Some(13)),
        RunState::TimedOut
    );
}

#[test]
fn a_resumed_run_records_only_its_own_attempts_spend() {
    let (_dir, store, run, data) = setup("resumed", 0);
    let state = std::fs::read_link(data.join(LINK))
        .unwrap()
        .join("state.json");
    let full = std::fs::read_to_string(&state).unwrap();
    // The first attempt stopped at round 1 having spent $0.75.
    std::fs::write(&state, r#"{"id":"fix-3f9a","round":1,"cost_usd":0.75}"#).unwrap();
    Baseline::save(&data);
    // The resumed attempt ends at the totals in STATE; saving again (the
    // run spawned a second time) keeps the first baseline.
    std::fs::write(&state, full).unwrap();
    Baseline::save(&data);
    assert_eq!(
        finish(&store, None, &run, &data, Some(0)),
        RunState::Succeeded
    );
    let got = store.get_run(&run.id).unwrap().unwrap();
    assert_eq!(got.cost_usd, Some(1.75));
    assert_eq!(got.num_turns, Some(3));
    // A fresh run (no baseline) records the totals; spend never goes negative.
    assert_eq!(
        Baseline::default().attempt(&Report::parse(r#"{"round":2,"cost_usd":0.5}"#)),
        (Some(0.5), Some(2))
    );
    let ahead = Baseline {
        cost_usd: Some(1.0),
        rounds: Some(5),
    };
    assert_eq!(
        ahead.attempt(&Report::parse(r#"{"round":2,"cost_usd":0.5}"#)),
        (Some(0.0), Some(0))
    );
}
