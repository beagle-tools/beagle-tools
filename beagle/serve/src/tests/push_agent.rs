//! agentd's failed and timed-out runs, end to end on the Mac side: the
//! record agentd writes, the follower, the phone's settings, and the APNs
//! payload, with an in-memory sender standing in for APNs.

// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use agent_core::types::{Run, RunState, Trigger};
use chrono::Utc;
use serde_json::Value;

use super::devices::Device;
use super::follow::Follower;
use super::*;

const RUN: &str = "triage-20260101000000-0a1b2c3d";
const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

fn run(id: &str) -> Run {
    let started = Utc::now() - chrono::Duration::minutes(3);
    Run {
        id: id.to_owned(),
        project: "ops".to_owned(),
        agent: "triage".to_owned(),
        state: RunState::Running,
        trigger: Trigger::Cron,
        parent_run_id: None,
        params: None,
        tmux_session: None,
        log_path: None,
        workdir: None,
        model: None,
        created_at: started,
        started_at: Some(started),
        finished_at: None,
        exit_code: None,
        cost_usd: None,
        num_turns: None,
        usage_json: None,
    }
}

/// What agentd writes when `run` ends in `state` (once per run).
fn finish(dir: &std::path::Path, run: &Run, state: RunState, exit_code: Option<i32>) -> bool {
    let record = agent_core::push::record(run, state, exit_code, None, Utc::now()).unwrap();
    agent_core::push::append_once(dir, &record).unwrap()
}

fn phone(settings: settings::Settings) -> Device {
    Device {
        mac_label: None,
        apns_token: Some("ab".repeat(32)),
        environment: Environment::Development,
        topic: "dev.beagletools.beagle".into(),
        name: "iPhone".into(),
        registered: "2026-11-25T00:00:00Z".into(),
        last_seen: "2026-11-25T00:00:00Z".into(),
        settings,
    }
}

#[derive(Debug, Default, Clone)]
struct Recorder(Arc<Mutex<Vec<Pending>>>);

impl Sender for Recorder {
    fn send(&mut self, pending: &Pending) -> Outcome {
        self.0.lock().unwrap().push(pending.clone());
        Outcome::sent("recorded".into())
    }
}

#[test]
fn the_catalog_lists_agent_with_one_event_on_by_default() {
    let catalog = settings::catalog_json();
    let agent = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "agent")
        .unwrap();
    assert_eq!(agent["name"], "Agent");
    assert_eq!(
        agent["events"],
        serde_json::json!([{ "kind": "run_failed", "label": "A run failed or timed out",
                             "default": true, "sound": true }])
    );
    let d = settings::defaults();
    assert!(settings::allows(&d, "agent", "run_failed"));
    assert!(!settings::allows(&d, "agent", "run_succeeded"));
    // A phone saved before agent existed gets its default.
    let mut old = d.clone();
    old.remove("agent");
    assert!(settings::allows(
        &settings::complete(&old),
        "agent",
        "run_failed"
    ));
}

#[test]
fn a_failed_run_becomes_one_push_that_opens_the_run() {
    let tmp = tempfile::tempdir().unwrap();
    let events = tmp.path().join("events");
    let store = DeviceStore::new(tmp.path().join("devices.json"));
    let mut quiet = settings::defaults();
    quiet.get_mut("agent").unwrap().enabled = false;
    store
        .update(|d| {
            d.devices.insert(PHONE.into(), phone(settings::defaults()));
            d.devices
                .insert("aaaaaaaa-0000-0000-0000-000000000002".into(), phone(quiet));
        })
        .unwrap();
    let tools = settings::CATALOG
        .iter()
        .map(|t| t.tool.to_owned())
        .collect();
    let mut follower = Follower::new(events.clone(), tmp.path().join("cursor.json"), tools);
    let recorder = Recorder::default();
    let sender: SharedSender = Arc::new(Mutex::new(Box::new(recorder.clone())));
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    assert!(finish(&events, &run(RUN), RunState::Failed, Some(1)));
    // The daemon restarts and finalizes the same run again: no second record.
    assert!(!finish(&events, &run(RUN), RunState::Failed, Some(1)));
    assert_eq!(tick(&mut follower, &store, &sender), 1);
    assert_eq!(
        tick(&mut follower, &store, &sender),
        0,
        "each event is sent once"
    );

    let sent = recorder.0.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let p = &sent[0];
    assert_eq!(p.device, PHONE);
    let body: Value = serde_json::from_slice(&apns::payload(p, None)).unwrap();
    assert_eq!(body["aps"]["alert"]["title"], "Agent · ops/triage");
    assert_eq!(body["aps"]["alert"]["subtitle"], "✖ Failed after 3m");
    assert_eq!(body["aps"]["alert"]["body"], "Exited with code 1.");
    assert_eq!(body["aps"]["thread-id"], "agent-ops");
    assert_eq!(body["aps"]["sound"], "default");
    assert_eq!(
        body["beagle"],
        serde_json::json!({ "tool": "agent", "kind": "run_failed",
                            "link": format!("beagle://agent/runs/{RUN}") })
    );
}

#[test]
fn a_timed_out_run_pushes_too_and_successes_never_do() {
    let tmp = tempfile::tempdir().unwrap();
    let events = tmp.path().join("events");
    let store = DeviceStore::new(tmp.path().join("devices.json"));
    store
        .update(|d| {
            d.devices.insert(PHONE.into(), phone(settings::defaults()));
        })
        .unwrap();
    let tools = settings::CATALOG
        .iter()
        .map(|t| t.tool.to_owned())
        .collect();
    let mut follower = Follower::new(events.clone(), tmp.path().join("cursor.json"), tools);
    let recorder = Recorder::default();
    let sender: SharedSender = Arc::new(Mutex::new(Box::new(recorder.clone())));
    tick(&mut follower, &store, &sender);

    assert!(
        agent_core::push::record(&run("a"), RunState::Succeeded, Some(0), None, Utc::now())
            .is_none()
    );
    assert!(finish(&events, &run("triage-2"), RunState::TimedOut, None));
    assert_eq!(tick(&mut follower, &store, &sender), 1);
    let p = recorder.0.lock().unwrap()[0].clone();
    assert_eq!(p.record.subtitle, "⏱ Timed out after 3m");
    assert_eq!(p.record.link, "beagle://agent/runs/triage-2");
}
