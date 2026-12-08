// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use beagle_utils::events::Record;
use serde_json::{json, Value};
use time::macros::datetime;

use super::*;
use crate::push::devices::{Device, Devices, Environment};
use crate::push::emit::{self, Emit};
use crate::push::{apns, route, settings};

fn rex(kind: &str) -> Record {
    emit::record(
        Emit {
            tool: TOOL.into(),
            kind: kind.into(),
            project: "session:01a251ad".into(),
            project_title: "api".into(),
            task_title: Some("tests".into()),
            body: "Allow edit to src/lib.rs?".into(),
            ..Emit::default()
        },
        datetime!(2026-12-08 10:00 UTC),
    )
    .unwrap()
}

fn phones(settings: settings::Settings) -> Devices {
    let mut devices = Devices::default();
    devices.devices.insert(
        "9b1deb4d-3b7d-4bad-9bdd-2b0d7b3dcb6d".into(),
        Device {
            apns_token: Some("ab".repeat(32)),
            environment: Environment::Development,
            topic: "dev.beagletools.beagle".into(),
            name: "iPhone".into(),
            registered: "2026-12-08T00:00:00Z".into(),
            last_seen: "2026-12-08T00:00:00Z".into(),
            settings,
        },
    );
    devices
}

#[test]
fn rex_is_in_the_catalog_with_its_defaults() {
    let d = settings::defaults();
    assert!(d["rex"].enabled);
    assert!(settings::allows(&d, "rex", "blocked"));
    assert!(settings::allows(&d, "rex", "done"));
    assert!(!settings::allows(&d, "rex", "notification"));
    for k in CATALOG {
        assert_eq!(k.sound, k.kind == "blocked", "{}", k.kind);
    }
    let served = settings::catalog_json();
    assert_eq!(served[1]["tool"], "rex");
    assert_eq!(served[1]["name"], "Rex");
}

#[test]
fn settings_saved_before_rex_get_its_defaults() {
    let mut old = settings::defaults();
    old.remove("rex");
    old.get_mut("scout").unwrap().enabled = false;
    let completed = settings::complete(&old);
    assert_eq!(
        completed["rex"],
        settings::tool_defaults(&settings::CATALOG[1])
    );
    assert!(!completed["scout"].enabled, "scout's own choice is kept");
    assert!(
        settings::allows(&old, "rex", "blocked"),
        "a missing tool is its defaults"
    );
}

#[test]
fn a_blocked_rex_event_pushes_with_sound_at_high_priority() {
    let sent = route(&rex("blocked"), &phones(settings::defaults()));
    assert_eq!(sent.len(), 1);
    let payload: Value = serde_json::from_slice(&apns::payload(&sent[0])).unwrap();
    assert_eq!(payload["aps"]["thread-id"], "rex-session:01a251ad");
    assert_eq!(payload["aps"]["sound"], "default");
    assert_eq!(payload["aps"]["alert"]["title"], "Rex · api");
    assert_eq!(payload["aps"]["alert"]["subtitle"], "■ Needs you: tests");
    assert_eq!(
        payload["beagle"],
        json!({"tool": "rex", "kind": "blocked", "link": "beagle://rex/sessions/session%3A01a251ad"})
    );
    assert!(apns::headers(&sent[0], 0).contains(&("apns-priority", "10".into())));
}

#[test]
fn done_is_silent_and_notification_is_off_by_default() {
    let devices = phones(settings::defaults());
    let done = route(&rex("done"), &devices);
    assert_eq!(done.len(), 1);
    let payload: Value = serde_json::from_slice(&apns::payload(&done[0])).unwrap();
    assert!(payload["aps"].get("sound").is_none());
    assert_eq!(payload["aps"]["alert"]["subtitle"], "✔ Done: tests");
    assert_eq!(route(&rex("notification"), &devices).len(), 0);

    let on = settings::parse(&json!({"rex": {"enabled": true, "events": {"notification": true}}}))
        .unwrap();
    assert_eq!(route(&rex("notification"), &phones(on)).len(), 1);
    let off = settings::parse(&json!({"rex": {"enabled": false}})).unwrap();
    assert_eq!(route(&rex("blocked"), &phones(off.clone())).len(), 0);
    assert!(
        settings::allows(&off, "scout", "blocked"),
        "scout is unchanged"
    );
}

#[test]
fn links_encode_the_session_and_subtitles_follow_the_kind() {
    assert_eq!(link("session:a b"), "beagle://rex/sessions/session%3Aa%20b");
    assert_eq!(subtitle("blocked", ""), "■ Needs you");
    assert_eq!(subtitle("notification", "build"), "● Notification: build");
}
