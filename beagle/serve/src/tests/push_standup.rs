//! `beagle standup done`, end to end on the Mac side: the record it writes,
//! the follower, the phone's settings, and the APNs payload, with an
//! in-memory sender standing in for APNs.

// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use ::standup::model::{ReportDate, ReportManifest};
use ::standup::push as standup;
use ::standup::store::Store;
use serde_json::Value;

use super::devices::Device;
use super::follow::Follower;
use super::*;

const DATE: &str = "2026-10-27";
const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

/// A written report for `DATE` under `root`, marked done into `events`.
fn done(root: &std::path::Path, events: &std::path::Path) {
    let store = Store::new(root);
    let date = ReportDate::parse(DATE).unwrap();
    let manifest = ReportManifest {
        title: Some("Gateway fix in review".into()),
        since: None,
        created: None,
    };
    store.create_report(date, &manifest).unwrap();
    std::fs::write(
        store.report_dir(date).join("overview.md"),
        "# Since last standup\n\nThe gateway fix is in review.\n",
    )
    .unwrap();
    let now = time::OffsetDateTime::now_utc();
    standup::done(&store, date, Some(events), now).unwrap();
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
fn the_catalog_lists_standup_with_ready_on_by_default() {
    let catalog = settings::catalog_json();
    let entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "standup")
        .unwrap();
    assert_eq!(entry["name"], "Standup");
    assert_eq!(
        entry["events"],
        serde_json::json!([
            { "kind": "ready", "label": "Your standup is ready",
              "default": true, "sound": false },
        ])
    );
    let d = settings::defaults();
    assert!(settings::allows(&d, "standup", "ready"));
    assert!(!settings::allows(&d, "standup", "blocked"));
    // A phone saved before standup existed gets its defaults.
    let mut old = d.clone();
    old.remove("standup");
    assert!(settings::allows(
        &settings::complete(&old),
        "standup",
        "ready"
    ));
}

#[test]
fn a_done_report_becomes_one_quiet_push_that_opens_the_report() {
    let tmp = tempfile::tempdir().unwrap();
    let mut quiet = settings::defaults();
    quiet.get_mut("standup").unwrap().enabled = false;
    let phones = vec![
        (PHONE, settings::defaults()),
        ("aaaaaaaa-0000-0000-0000-000000000002", quiet),
    ];
    let (mut follower, store, sender, recorder) = serve(tmp.path(), phones);
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    done(&tmp.path().join("root"), &tmp.path().join("events"));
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
    assert_eq!(body["aps"]["alert"]["title"], "Standup · 2026-10-27");
    assert_eq!(body["aps"]["alert"]["subtitle"], "Gateway fix in review");
    assert_eq!(
        body["aps"]["alert"]["body"],
        "The gateway fix is in review."
    );
    assert_eq!(body["aps"]["thread-id"], format!("standup-{DATE}"));
    assert!(body["aps"].get("sound").is_none(), "{body}");
    assert_eq!(
        body["beagle"],
        serde_json::json!({ "tool": "standup", "kind": "ready",
                            "link": format!("beagle://standup/{DATE}") })
    );
}
