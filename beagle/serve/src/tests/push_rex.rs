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
            mac_label: None,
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
    let payload: Value = serde_json::from_slice(&apns::payload(&sent[0], None)).unwrap();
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
    let payload: Value = serde_json::from_slice(&apns::payload(&done[0], None)).unwrap();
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
fn working_is_recorded_but_never_pushed_or_listed() {
    let r = rex("working");
    assert_eq!(r.subtitle, "● Working: tests");
    let mut all_on = settings::defaults();
    let entry = all_on.get_mut("rex").unwrap();
    entry.events.insert("working".into(), true);
    assert!(!settings::allows(&all_on, "rex", "working"));
    assert_eq!(route(&r, &phones(all_on)).len(), 0);
    assert!(
        settings::parse(&json!({"rex": {"enabled": true, "events": {"working": true}}})).is_err()
    );
    let served = settings::catalog_json();
    let kinds: Vec<&str> = served[1]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["blocked", "done", "notification"]);
    assert!(!settings::defaults()["rex"].events.contains_key("working"));
}

#[test]
fn rex_pushes_collapse_per_session_and_scout_does_not() {
    let sent = route(&rex("done"), &phones(settings::defaults()));
    let headers = apns::headers(&sent[0], 0);
    assert!(headers.contains(&("apns-collapse-id", "rex-session:01a251ad".into())));
    let long = format!("session:{}", "f".repeat(80));
    let id = apns::collapse_id(&long);
    assert!(id.len() <= apns::MAX_COLLAPSE_ID, "{id}");
    assert!(id.starts_with("rex-"));
    assert_eq!(id, apns::collapse_id(&long), "stable");
    assert_ne!(id, apns::collapse_id(&format!("{long}0")));
    let real = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b";
    assert_eq!(apns::collapse_id(real), format!("rex-{real}"));

    let mut scout = rex("done");
    scout.tool = "scout".into();
    let pending = crate::push::Pending {
        record: scout,
        ..sent[0].clone()
    };
    assert!(apns::headers(&pending, 0)
        .iter()
        .all(|(name, _)| *name != "apns-collapse-id"));
}

#[test]
fn links_encode_the_session_and_subtitles_follow_the_kind() {
    assert_eq!(link("session:a b"), "beagle://rex/sessions/session%3Aa%20b");
    assert_eq!(subtitle("blocked", ""), "■ Needs you");
    assert_eq!(subtitle("notification", "build"), "● Notification: build");
}

#[test]
fn a_summary_is_the_first_line_that_says_something() {
    let message = "## Rex v2 is **ready** and in review as PR #107\n\n- tests pass\n";
    assert_eq!(summary(message), "Rex v2 is ready and in review as PR #107");
    assert_eq!(summary("- `cargo test` passes"), "cargo test passes");
    assert_eq!(summary("1. Merge it"), "Merge it");
    assert_eq!(summary("\x1b[32mok\x1b[0m\r\n"), "ok");
    assert_eq!(summary(""), "");
    assert_eq!(summary("\n\n   \n"), "");
}

#[test]
fn a_summary_skips_tables_rules_and_fences() {
    let table = "| # | Task |\n| --- | --- |\n| 22 | Fleet app |\n\nTwo tasks are left.";
    assert_eq!(summary(table), "Two tasks are left.");
    assert_eq!(summary("```sh\nbrew upgrade\n```"), "brew upgrade");
    assert_eq!(summary("---\nDone."), "Done.");
    assert_eq!(summary("…\nthe tail"), "the tail");
}

#[test]
fn a_long_summary_is_cut_on_a_word() {
    let long = "word ".repeat(100);
    let s = summary(&long);
    assert!(s.chars().count() <= SUMMARY_CHARS, "{s}");
    assert!(s.ends_with("word…"), "{s}");
    assert!(!s.contains('\n'));

    let wide = "é".repeat(500);
    let s = summary(&wide);
    assert_eq!(s.chars().count(), SUMMARY_CHARS);
    assert!(s.ends_with('…'));
}

#[test]
fn a_rex_record_carries_only_the_summary() {
    let r = emit::record(
        Emit {
            tool: TOOL.into(),
            kind: "done".into(),
            project: "session:1".into(),
            body: format!("All green, merged.\n\n{}", "detail line\n".repeat(200)),
            ..Emit::default()
        },
        datetime!(2026-12-08 10:00 UTC),
    )
    .unwrap();
    assert_eq!(r.body, "All green, merged.");
}
