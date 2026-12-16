//! The sandbox's blocked, done, failed and started runs, end to end on the
//! Mac side: the record the runner writes, the follower, the phone's
//! settings, and the APNs payload, with an in-memory sender standing in
//! for APNs.

// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use ::sandbox::push as sandbox;
use ::sandbox::stop::StopReason;
use serde_json::Value;

use super::devices::Device;
use super::follow::Follower;
use super::*;

const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

const RUN: sandbox::Run<'static> = sandbox::Run {
    id: "fix-retry-3f9a",
    attempt: 1,
    plan_title: "Retry the uploader",
    repo: Some("acme/widgets"),
};

/// What the runner writes for `event`.
fn write(dir: &std::path::Path, event: sandbox::Event<'_>) {
    if let Some(record) = sandbox::record(&RUN, event, time::OffsetDateTime::now_utc()) {
        sandbox::emit(Some(dir), &record);
    }
}

fn stop(reason: StopReason) -> sandbox::Event<'static> {
    sandbox::Event::Stopped {
        reason,
        summary: None,
        prs: &[12],
    }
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

fn serve(
    tmp: &std::path::Path,
    settings: settings::Settings,
) -> (Follower, DeviceStore, SharedSender, Recorder) {
    let store = DeviceStore::new(tmp.join("devices.json"));
    store
        .update(|d| {
            d.devices.insert(PHONE.into(), phone(settings));
        })
        .unwrap();
    let tools = settings::CATALOG
        .iter()
        .map(|t| t.tool.to_owned())
        .collect();
    let follower = Follower::new(tmp.join("events"), tmp.join("cursor.json"), tools);
    let recorder = Recorder::default();
    let sender: SharedSender = Arc::new(Mutex::new(Box::new(recorder.clone())));
    (follower, store, sender, recorder)
}

#[test]
fn the_catalog_lists_the_sandbox_with_started_off() {
    let catalog = settings::catalog_json();
    let entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "sandbox")
        .unwrap();
    assert_eq!(entry["name"], "Sandbox");
    assert_eq!(
        entry["events"],
        serde_json::json!([
            { "kind": "blocked", "label": "A run is blocked (needs you)",
              "default": true, "sound": true },
            { "kind": "done", "label": "A run is done",
              "default": true, "sound": false },
            { "kind": "failed", "label": "A run hit a limit or crashed",
              "default": true, "sound": true },
            { "kind": "started", "label": "A run starts",
              "default": false, "sound": false },
        ])
    );
    let d = settings::defaults();
    for kind in ["blocked", "done", "failed"] {
        assert!(settings::allows(&d, "sandbox", kind), "{kind}");
    }
    assert!(!settings::allows(&d, "sandbox", "started"));
    assert!(!settings::allows(&d, "sandbox", "killed"));
    // A phone saved before the sandbox existed gets its defaults.
    let mut old = d.clone();
    old.remove("sandbox");
    assert!(settings::allows(
        &settings::complete(&old),
        "sandbox",
        "blocked"
    ));
}

#[test]
fn a_blocked_run_is_one_urgent_push_that_opens_the_sandbox() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut follower, store, sender, recorder) = serve(tmp.path(), settings::defaults());
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    let dir = tmp.path().join("events");
    write(&dir, sandbox::Event::Started);
    write(&dir, stop(StopReason::BlockedAuth));
    write(&dir, stop(StopReason::BlockedAuth));
    // Started is off by default; blocked is written once.
    assert_eq!(tick(&mut follower, &store, &sender), 1);

    let sent = recorder.0.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let p = &sent[0];
    let body: Value = serde_json::from_slice(&apns::payload(p, None)).unwrap();
    assert_eq!(body["aps"]["alert"]["title"], "Sandbox · blocked");
    assert_eq!(body["aps"]["alert"]["subtitle"], "fix-retry-3f9a");
    assert!(body["aps"]["alert"]["body"]
        .as_str()
        .unwrap()
        .starts_with("Needs a login.\nNext: "));
    assert_eq!(body["aps"]["thread-id"], "sandbox-fix-retry-3f9a");
    assert_eq!(body["aps"]["sound"], "default");
    assert_eq!(
        body["beagle"],
        serde_json::json!({ "tool": "sandbox", "kind": "blocked",
                            "link": "beagle://sandbox/fix-retry-3f9a" })
    );
    let headers = apns::headers(p, 0);
    assert!(headers.contains(&("apns-priority", "10".to_owned())));
}

#[test]
fn done_and_failed_push_and_killed_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut follower, store, sender, recorder) = serve(tmp.path(), settings::defaults());
    tick(&mut follower, &store, &sender);

    let dir = tmp.path().join("events");
    write(&dir, stop(StopReason::Killed));
    write(&dir, stop(StopReason::Done));
    write(&dir, stop(StopReason::Budget));
    assert_eq!(tick(&mut follower, &store, &sender), 2);
    let sent: Vec<(String, String)> = recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|p| (p.record.kind.clone(), p.record.body.clone()))
        .collect();
    assert_eq!(sent[0].0, "done");
    assert_eq!(
        sent[0].1,
        "Retry the uploader\n1 draft PR.\nhttps://github.com/acme/widgets/pull/12"
    );
    assert_eq!(sent[1].0, "failed");
    assert!(sent[1].1.starts_with("Hit its spend or iteration limit."));
}
