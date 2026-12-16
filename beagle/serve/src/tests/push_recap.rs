//! Recap's merged/closed PRs, new comments and finished write-ups, end to
//! end on the Mac side: the record recap writes, the follower, the phone's
//! settings, and the APNs payload, with an in-memory sender standing in
//! for APNs.

// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use ::recap::model::{PrState, RecapId, RecapManifest};
use ::recap::push as recap;
use serde_json::Value;

use super::devices::Device;
use super::follow::Follower;
use super::*;

const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

fn pr() -> RecapManifest {
    RecapManifest {
        repo: "acme/widgets".into(),
        number: 12,
        title: "Retry the uploader".into(),
        url: "https://github.com/acme/widgets/pull/12".into(),
        state: PrState::Merged,
        author: Some("me".into()),
        branch: None,
        base: None,
        ticket: None,
        ticket_url: None,
        additions: 1,
        deletions: 1,
        files: 1,
        created: None,
        updated: None,
        merged_at: None,
    }
}

/// What recap writes for `event` on `widgets-12`.
fn write(dir: &std::path::Path, event: recap::Event<'_>) {
    let id = RecapId::new("widgets-12").unwrap();
    let record = recap::record(&id, &pr(), event, time::OffsetDateTime::now_utc());
    recap::emit(Some(dir), &record);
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
fn the_catalog_lists_recap_with_three_quiet_events_on_by_default() {
    let catalog = settings::catalog_json();
    let entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "recap")
        .unwrap();
    assert_eq!(entry["name"], "Recap");
    assert_eq!(
        entry["events"],
        serde_json::json!([
            { "kind": "pr_closed", "label": "Your PR merged or closed",
              "default": true, "sound": false },
            { "kind": "new_comments", "label": "New comments on your PR",
              "default": true, "sound": false },
            { "kind": "ready", "label": "A recap is ready",
              "default": true, "sound": false },
        ])
    );
    let d = settings::defaults();
    for kind in ["pr_closed", "new_comments", "ready"] {
        assert!(settings::allows(&d, "recap", kind), "{kind}");
    }
    assert!(!settings::allows(&d, "recap", "opened"));
    // A phone saved before recap existed gets its defaults.
    let mut old = d.clone();
    old.remove("recap");
    assert!(settings::allows(
        &settings::complete(&old),
        "recap",
        "ready"
    ));
}

#[test]
fn a_merged_pr_becomes_one_quiet_push_that_opens_the_recap() {
    let tmp = tempfile::tempdir().unwrap();
    let mut quiet = settings::defaults();
    quiet.get_mut("recap").unwrap().enabled = false;
    let phones = vec![
        (PHONE, settings::defaults()),
        ("aaaaaaaa-0000-0000-0000-000000000002", quiet),
    ];
    let (mut follower, store, sender, recorder) = serve(tmp.path(), phones);
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    write(
        &tmp.path().join("events"),
        recap::Event::Closed(PrState::Merged),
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
    assert_eq!(body["aps"]["alert"]["title"], "Recap · acme/widgets#12");
    assert_eq!(body["aps"]["alert"]["subtitle"], "Retry the uploader");
    assert_eq!(body["aps"]["alert"]["body"], "✔ Merged");
    assert_eq!(body["aps"]["thread-id"], "recap-widgets-12");
    assert!(body["aps"].get("sound").is_none(), "{body}");
    assert_eq!(
        body["beagle"],
        serde_json::json!({ "tool": "recap", "kind": "pr_closed",
                            "link": "beagle://recap/widgets-12" })
    );
}

#[test]
fn new_comments_and_a_ready_write_up_each_push() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut follower, store, sender, recorder) =
        serve(tmp.path(), vec![(PHONE, settings::defaults())]);
    tick(&mut follower, &store, &sender);

    let dir = tmp.path().join("events");
    write(&dir, recap::Event::NewComments(3));
    write(
        &dir,
        recap::Event::Ready {
            line: "Uploads now retry.",
        },
    );
    assert_eq!(tick(&mut follower, &store, &sender), 2);
    let bodies: Vec<String> = recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|p| p.record.body.clone())
        .collect();
    assert_eq!(bodies, ["3 new comments", "Uploads now retry."]);
}
