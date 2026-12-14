//! Live-work detection over temp stores: an agentd `state.db`, crew lead
//! records and an empty sandbox home. Never the user's own.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use agent_core::types::{AgentSpec, Trigger};

use super::*;

fn spec(name: &str, runner: &str, feature: Option<&str>) -> AgentSpec {
    serde_json::from_value(serde_json::json!({
        "project": "p", "name": name, "runner": runner, "command": "true",
        "workdir": "/tmp", "feature": feature,
    }))
    .unwrap()
}

fn sources(dir: &Path) -> Sources {
    Sources {
        agentd_db: Some(dir.join("agentd/state.db")),
        home: dir.join("home"),
        crew_state: Some(dir.join("crew")),
    }
}

#[test]
fn nothing_is_live_on_an_empty_machine() {
    let dir = tempfile::tempdir().unwrap();
    let src = sources(dir.path());
    // (sandbox runs are left out: in host-user mode they live outside HOME.)
    for tool in ["agent", "recap", "crew", "rca"] {
        assert_eq!(live_work(tool, &src), Vec::<String>::new(), "{tool}");
    }
    assert_eq!(refusal(&["agent", "crew"], &src), None);
    assert!(
        !dir.path().join("agentd/state.db").exists(),
        "never created"
    );
}

#[test]
fn agentd_runs_count_for_agent_and_for_the_tool_their_job_belongs_to() {
    let dir = tempfile::tempdir().unwrap();
    let src = sources(dir.path());
    let db = src.agentd_db.clone().unwrap();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let mut store = Store::open(&db).unwrap();
    store
        .reconcile_agents(&[
            spec("writer", "script", Some("recap")),
            spec("plain", "script", None),
            spec("boxed", "sandbox", None),
        ])
        .unwrap();
    let recap = store
        .create_pending_run("p", "writer", Trigger::Cron, None, None, None)
        .unwrap();
    store
        .create_pending_run("p", "boxed", Trigger::Manual, None, None, None)
        .unwrap();
    drop(store);

    let lines = live_work("recap", &src);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(&recap.id), "{lines:?}");
    assert!(lines[0].contains("p/writer"), "{lines:?}");
    assert!(lines[0].contains(&format!("beagle agent kill {}", recap.id)));
    assert_eq!(live_work("tandem", &src), Vec::<String>::new());
    assert_eq!(
        agentd_runs("sandbox", Some(&db)).len(),
        1,
        "runner: sandbox"
    );
    assert_eq!(live_work("agent", &src).len(), 2, "every run");

    let message = refusal(&["recap"], &src).unwrap();
    assert!(message.starts_with("recap has live work:"), "{message}");
    assert!(message.contains("--force"), "{message}");
}

fn lead(project: &str, state: &str, pid: Option<u32>) -> serde_json::Value {
    serde_json::json!({
        "v": 1, "project": project, "state": state, "session_id": "s",
        "name": format!("lead-{project}"), "dir": "/tmp",
        "claude": {"path": "/bin/claude", "version": null},
        "model": "m", "effort": null, "role_prompt_file": "/tmp/r.md",
        "role_prompt_sha256": "x",
        "rex": {"session_id": "", "window_id": "", "block_id": ""},
        "pid": pid, "window_label": "l", "started_at": "2026-12-14T00:00:00Z",
    })
}

#[test]
fn crew_sessions_count_only_while_their_process_runs() {
    let dir = tempfile::tempdir().unwrap();
    let src = sources(dir.path());
    let leads = dir.path().join("crew/leads");
    std::fs::create_dir_all(&leads).unwrap();
    let write = |name: &str, value: serde_json::Value| {
        std::fs::write(leads.join(name), value.to_string()).unwrap();
    };
    write("dead.json", lead("dead", "alive", Some(u32::MAX - 1)));
    write(
        "stopped.json",
        lead("stopped", "stopped", Some(std::process::id())),
    );
    assert_eq!(live_work("crew", &src), Vec::<String>::new());

    write("live.json", lead("live", "alive", Some(std::process::id())));
    let lines = live_work("crew", &src);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("lead-live"), "{lines:?}");
    assert!(lines[0].contains("beagle crew stop --all"), "{lines:?}");
    assert_eq!(
        live_work("scout", &src),
        Vec::<String>::new(),
        "only crew's own"
    );
}
