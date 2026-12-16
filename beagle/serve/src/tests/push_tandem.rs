//! Tandem's ready and failed reviews, end to end on the Mac side: the
//! record the review queue writes, the follower, the phone's settings, and
//! the APNs payload, with an in-memory sender standing in for APNs.

// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use serde_json::Value;
use tandem_tui::push as tandem;

use super::devices::Device;
use super::follow::Follower;
use super::*;

const PR: &str = "acme/widgets#12";
const LINK: &str = "beagle://tandem/acme/widgets/12";
const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

/// What the review queue writes when the review of `acme/widgets#12` ends
/// in `outcome`.
fn finish(dir: &std::path::Path, outcome: tandem::Outcome<'_>) {
    let review = tandem::Review {
        repo: "acme/widgets",
        number: 12,
        run_id: "run-1",
        agent: "claude",
    };
    let record = tandem::record(review, outcome, chrono::Utc::now());
    tandem::emit(Some(dir), &record);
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
fn the_catalog_lists_tandem_with_three_quiet_events_on_by_default() {
    let catalog = settings::catalog_json();
    let entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "tandem")
        .unwrap();
    assert_eq!(entry["name"], "Tandem");
    assert_eq!(
        entry["events"],
        serde_json::json!([
            { "kind": "review_ready", "label": "A review is ready",
              "default": true, "sound": false },
            { "kind": "review_lgtm", "label": "A review says LGTM",
              "default": true, "sound": false },
            { "kind": "review_failed", "label": "A review failed",
              "default": true, "sound": false },
        ])
    );
    let d = settings::defaults();
    assert!(settings::allows(&d, "tandem", "review_ready"));
    assert!(settings::allows(&d, "tandem", "review_lgtm"));
    assert!(settings::allows(&d, "tandem", "review_failed"));
    assert!(!settings::allows(&d, "tandem", "review_started"));
    // A phone saved before tandem existed gets its defaults.
    let mut old = d.clone();
    old.remove("tandem");
    assert!(settings::allows(
        &settings::complete(&old),
        "tandem",
        "review_failed"
    ));
}

#[test]
fn a_ready_review_becomes_one_quiet_push_that_opens_the_app() {
    let tmp = tempfile::tempdir().unwrap();
    let mut quiet = settings::defaults();
    quiet.get_mut("tandem").unwrap().enabled = false;
    let phones = vec![
        (PHONE, settings::defaults()),
        ("aaaaaaaa-0000-0000-0000-000000000002", quiet),
    ];
    let (mut follower, store, sender, recorder) = serve(tmp.path(), phones);
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    let outcome = tandem::Outcome::Ready {
        verdict: "Mergeable with suggestions",
        comments: 3,
    };
    finish(&tmp.path().join("events"), outcome);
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
    assert_eq!(body["aps"]["alert"]["title"], format!("Tandem · {PR}"));
    assert_eq!(body["aps"]["alert"]["subtitle"], "✔ Review ready");
    assert_eq!(
        body["aps"]["alert"]["body"],
        "Mergeable with suggestions · 3 comments"
    );
    assert_eq!(body["aps"]["thread-id"], format!("tandem-{PR}"));
    assert!(body["aps"].get("sound").is_none(), "{body}");
    assert_eq!(
        body["beagle"],
        serde_json::json!({ "tool": "tandem", "kind": "review_ready", "link": LINK })
    );
}

#[test]
fn a_failed_review_pushes_quietly_with_the_errors_first_line() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut follower, store, sender, recorder) =
        serve(tmp.path(), vec![(PHONE, settings::defaults())]);
    tick(&mut follower, &store, &sender);

    let outcome = tandem::Outcome::Failed {
        error: "reviewer timed out\nafter 30m",
    };
    finish(&tmp.path().join("events"), outcome);
    assert_eq!(tick(&mut follower, &store, &sender), 1);
    let p = recorder.0.lock().unwrap()[0].clone();
    let body: Value = serde_json::from_slice(&apns::payload(&p, None)).unwrap();
    assert_eq!(body["aps"]["alert"]["subtitle"], "✖ Review failed");
    assert_eq!(body["aps"]["alert"]["body"], "reviewer timed out");
    assert!(body["aps"].get("sound").is_none(), "{body}");
    assert_eq!(p.record.kind, "review_failed");
    assert_eq!(p.record.link, LINK);
}
