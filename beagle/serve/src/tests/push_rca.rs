//! The RCA agent's opened fix PRs and given-up jobs, end to end on the Mac
//! side: the record the agent writes, the follower, the phone's settings,
//! and the APNs payload, with an in-memory sender standing in for APNs.

// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use beagle_agent::push as rca;
use serde_json::Value;

use super::devices::Device;
use super::follow::Follower;
use super::*;

const RCA: &str = "2026-01-01-alpha";
const PR: &str = "https://github.com/acme/widgets/pull/7";
const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

/// What the RCA agent writes when the job for `RCA` ends in `outcome`.
fn finish(dir: &std::path::Path, outcome: rca::Outcome<'_>) {
    let now = time::OffsetDateTime::now_utc();
    let record = rca::record(RCA, Some("Payments API OOM"), outcome, now);
    rca::emit(Some(dir), &record);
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

/// The follower, the phone store with `phones` in it, and a recording sender.
fn serve(
    tmp: &std::path::Path,
    phones: Vec<(&str, settings::Settings)>,
) -> (Follower, DeviceStore, SharedSender, Recorder) {
    let store = DeviceStore::new(tmp.join("devices.json"));
    store
        .update(|d| {
            for (id, s) in phones {
                d.devices.insert(id.into(), phone(s));
            }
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
fn the_catalog_lists_rca_with_two_events_on_by_default() {
    let catalog = settings::catalog_json();
    let entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "rca")
        .unwrap();
    assert_eq!(entry["name"], "RCA");
    assert_eq!(
        entry["events"],
        serde_json::json!([
            { "kind": "fix_pr_opened", "label": "An RCA fix PR is open",
              "default": true, "sound": false },
            { "kind": "gave_up", "label": "The RCA agent gave up",
              "default": true, "sound": true },
        ])
    );
    let d = settings::defaults();
    assert!(settings::allows(&d, "rca", "fix_pr_opened"));
    assert!(settings::allows(&d, "rca", "gave_up"));
    assert!(!settings::allows(&d, "rca", "final_review"));
    // A phone saved before rca existed gets its defaults.
    let mut old = d.clone();
    old.remove("rca");
    assert!(settings::allows(
        &settings::complete(&old),
        "rca",
        "gave_up"
    ));
}

#[test]
fn an_opened_fix_pr_becomes_one_quiet_push_that_opens_the_rca() {
    let tmp = tempfile::tempdir().unwrap();
    let mut quiet = settings::defaults();
    quiet.get_mut("rca").unwrap().enabled = false;
    let phones = vec![
        (PHONE, settings::defaults()),
        ("aaaaaaaa-0000-0000-0000-000000000002", quiet),
    ];
    let (mut follower, store, sender, recorder) = serve(tmp.path(), phones);
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    finish(
        &tmp.path().join("events"),
        rca::Outcome::FixPrOpened { pr_url: PR },
    );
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
    assert_eq!(body["aps"]["alert"]["title"], "RCA · Payments API OOM");
    assert_eq!(body["aps"]["alert"]["subtitle"], "✔ Fix PR opened");
    assert_eq!(body["aps"]["alert"]["body"], PR);
    assert_eq!(body["aps"]["thread-id"], format!("rca-{RCA}"));
    assert!(body["aps"].get("sound").is_none(), "{body}");
    assert_eq!(
        body["beagle"],
        serde_json::json!({ "tool": "rca", "kind": "fix_pr_opened",
                            "link": format!("beagle://rca/{RCA}") })
    );
}

#[test]
fn a_given_up_job_pushes_with_sound_and_the_last_error() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut follower, store, sender, recorder) =
        serve(tmp.path(), vec![(PHONE, settings::defaults())]);
    tick(&mut follower, &store, &sender);

    let outcome = rca::Outcome::GaveUp {
        attempts: 3,
        error: "claude made no commits",
    };
    finish(&tmp.path().join("events"), outcome);
    assert_eq!(tick(&mut follower, &store, &sender), 1);
    let p = recorder.0.lock().unwrap()[0].clone();
    let body: Value = serde_json::from_slice(&apns::payload(&p, None)).unwrap();
    assert_eq!(
        body["aps"]["alert"]["subtitle"],
        "✖ Gave up after 3 attempts"
    );
    assert_eq!(body["aps"]["alert"]["body"], "claude made no commits");
    assert_eq!(body["aps"]["sound"], "default");
    assert_eq!(p.record.link, format!("beagle://rca/{RCA}"));
}
