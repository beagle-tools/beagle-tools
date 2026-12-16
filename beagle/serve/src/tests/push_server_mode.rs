// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use time::macros::datetime;

use super::*;
use crate::api::server_mode::ServerMode;
use crate::push::devices::{Device, DeviceStore, Environment};
use crate::push::follow::Follower;
use crate::push::{apns, settings, tick, Outcome, Pending, Sender, SharedSender};

/// 2026-12-08 17:00 UTC, the fake clock's zero.
const T0: i64 = 1_796_749_200;
const SINCE: i64 = T0 - 8 * 3600;

thread_local! {
    /// What the fake reader returns (each test runs on its own thread).
    static MODE: RefCell<ServerMode> = RefCell::new(ServerMode::default());
}

#[allow(clippy::unnecessary_wraps)] // a Reader returns a Result
fn read() -> std::result::Result<ServerMode, String> {
    Ok(MODE.with(|m| m.borrow().clone()))
}

fn set(on: bool, since: i64, until: Option<i64>) {
    MODE.with(|m| {
        *m.borrow_mut() = ServerMode {
            on,
            since: Some(since),
            until,
            ..ServerMode::default()
        };
    });
}

fn clock(epoch: i64) -> String {
    format!("@{epoch}")
}

fn alert(dir: &Path) -> Alert {
    Alert::new(read, dir.join(MARKER), dir.join("events"), clock)
}

fn at(secs: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(T0 + secs).unwrap()
}

fn spooled(dir: &Path) -> Vec<Record> {
    let path = beagle_utils::events::spool(&dir.join("events"), TOOL);
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn one_push_at_fifteen_minutes_left_and_never_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let a = alert(tmp.path());
    let until = T0 + 16 * 60;
    set(true, SINCE, Some(until));
    assert!(a.check(at(0)).is_none(), "16 min left: not yet");
    let r = a.check(at(60)).expect("15 min left");
    assert_eq!(r.tool, "server-mode");
    assert_eq!(r.kind, "ending_soon");
    assert_eq!(r.title, "Server mode · ends in 15 min");
    assert_eq!(
        r.body,
        format!("Mac sleeps at @{until} — tap to give it more time")
    );
    assert_eq!(r.subtitle, "");
    assert_eq!(r.link, "beagle://server-mode/extend");
    assert_eq!(r.project, "session");
    assert_eq!(r.time, "2026-12-08T17:01:00Z");
    for later in [61, 120, 600, 959] {
        assert!(a.check(at(later)).is_none(), "{later}");
    }
    // A restarted serve remembers it.
    assert!(alert(tmp.path()).check(at(300)).is_none());
    assert_eq!(spooled(tmp.path()), vec![r]);
}

#[test]
fn an_extend_past_fifteen_minutes_re_arms_it() {
    let tmp = tempfile::tempdir().unwrap();
    let a = alert(tmp.path());
    set(true, SINCE, Some(T0 + 15 * 60));
    assert!(a.check(at(0)).is_some());
    // Extended by 10 min at 10 min left: 20 min left, seen by a check.
    set(true, SINCE, Some(T0 + 25 * 60));
    assert!(a.check(at(5 * 60)).is_none());
    let r = a.check(at(10 * 60)).expect("the new end approaches");
    assert_eq!(
        r.body,
        format!("Mac sleeps at @{} — tap to give it more time", T0 + 25 * 60)
    );
    assert!(a.check(at(11 * 60)).is_none());
    assert_eq!(spooled(tmp.path()).len(), 2);
}

#[test]
fn an_extend_that_stays_within_fifteen_minutes_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let a = alert(tmp.path());
    set(true, SINCE, Some(T0 + 15 * 60));
    assert!(a.check(at(0)).is_some());
    // 5 min left, extended by 6 min: 11 min left, never past 15.
    set(true, SINCE, Some(T0 + 21 * 60));
    for t in [10 * 60, 12 * 60, 20 * 60] {
        assert!(a.check(at(t)).is_none(), "{t}");
    }
}

#[test]
fn a_big_extend_while_serve_was_down_re_arms_it_too() {
    let tmp = tempfile::tempdir().unwrap();
    set(true, SINCE, Some(T0 + 15 * 60));
    assert!(alert(tmp.path()).check(at(0)).is_some());
    // serve was down while the end moved an hour; back with 10 min left.
    set(true, SINCE, Some(T0 + 75 * 60));
    assert!(alert(tmp.path()).check(at(65 * 60)).is_some());
}

#[test]
fn a_new_session_gets_its_own_push() {
    let tmp = tempfile::tempdir().unwrap();
    let a = alert(tmp.path());
    set(true, SINCE, Some(T0 + 10 * 60));
    assert!(a.check(at(0)).is_some());
    set(true, T0 + 60, Some(T0 + 60 + 14 * 60));
    let r = a.check(at(120)).expect("another session");
    assert_eq!(r.title, "Server mode · ends in 13 min");
}

#[test]
fn nothing_when_off_untimed_or_past_the_end() {
    let tmp = tempfile::tempdir().unwrap();
    let a = alert(tmp.path());
    set(false, SINCE, Some(T0 + 60));
    assert!(a.check(at(0)).is_none(), "off");
    set(true, SINCE, None);
    assert!(a.check(at(0)).is_none(), "no timer");
    set(true, SINCE, Some(T0));
    assert!(a.check(at(0)).is_none(), "already over");
    assert_eq!(spooled(tmp.path()), Vec::<Record>::new());
    assert!(!tmp.path().join(MARKER).exists());
}

#[test]
fn poll_reads_at_most_every_thirty_seconds() {
    let tmp = tempfile::tempdir().unwrap();
    let mut a = alert(tmp.path());
    set(true, SINCE, Some(T0 + 16 * 60));
    assert!(a.poll(at(0)).is_none());
    assert!(a.poll(at(60)).is_some());
    let tmp = tempfile::tempdir().unwrap();
    let mut a = alert(tmp.path());
    assert!(a.poll(at(0)).is_none());
    assert!(a.poll(at(29 + 60)).is_some());
    let mut b = alert(tempfile::tempdir().unwrap().path());
    assert!(b.poll(at(50)).is_none(), "16 min less 50 s");
    assert!(b.poll(at(70)).is_none(), "not due: read 20 s ago");
}

#[test]
fn it_is_in_the_catalog_on_by_default_with_a_sound() {
    let k = settings::kind("server-mode", "ending_soon").unwrap();
    assert_eq!(k.label, "Server mode is about to end");
    assert!(k.default && k.sound);
    assert!(settings::allows(
        &settings::defaults(),
        "server-mode",
        "ending_soon"
    ));
    let catalog = settings::catalog_json();
    let entry = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tool"] == "server-mode")
        .unwrap();
    assert_eq!(entry["name"], "Server mode");
    assert_eq!(entry["events"][0]["kind"], "ending_soon");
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
fn the_spool_follower_delivers_it_with_its_tool_link_and_sound() {
    let tmp = tempfile::tempdir().unwrap();
    let store = DeviceStore::new(tmp.path().join("devices.json"));
    store
        .update(|d| {
            d.devices.insert(
                "aaaaaaaa-0000-0000-0000-000000000001".into(),
                Device {
                    mac_label: None,
                    apns_token: Some("ab".repeat(32)),
                    environment: Environment::Development,
                    topic: "dev.beagletools.beagle".into(),
                    name: "iPhone".into(),
                    registered: "2026-12-08T00:00:00Z".into(),
                    last_seen: "2026-12-08T00:00:00Z".into(),
                    settings: settings::defaults(),
                },
            );
        })
        .unwrap();
    let mut follower = Follower::new(
        tmp.path().join("events"),
        tmp.path().join("cursor.json"),
        settings::CATALOG
            .iter()
            .map(|t| t.tool.to_owned())
            .collect(),
    );
    let recorder = Recorder::default();
    let sender: SharedSender = Arc::new(Mutex::new(Box::new(recorder.clone())));
    assert_eq!(tick(&mut follower, &store, &sender), 0);

    // Now, so the follower doesn't drop it as stale.
    let now = OffsetDateTime::now_utc().unix_timestamp();
    set(true, SINCE, Some(now + 14 * 60));
    let a = alert(tmp.path());
    assert!(a
        .check(OffsetDateTime::from_unix_timestamp(now).unwrap())
        .is_some());
    assert_eq!(tick(&mut follower, &store, &sender), 1);
    let sent = recorder.0.lock().unwrap().clone();
    let payload: Value = serde_json::from_slice(&apns::payload(&sent[0], None)).unwrap();
    assert_eq!(payload["beagle"]["tool"], "server-mode");
    assert_eq!(payload["beagle"]["kind"], "ending_soon");
    assert_eq!(payload["beagle"]["link"], "beagle://server-mode/extend");
    assert_eq!(payload["aps"]["sound"], "default");
    assert_eq!(payload["aps"]["thread-id"], "server-mode-session");
    assert_eq!(
        payload["aps"]["alert"]["title"],
        "Server mode · ends in 14 min"
    );
    assert_eq!(tick(&mut follower, &store, &sender), 0, "sent once");
    // Urgent, and gone once server mode would have ended.
    let headers = apns::headers(&sent[0], 1_000);
    assert!(headers.contains(&("apns-priority", "10".to_owned())));
    assert!(headers.contains(&("apns-expiration", "1900".to_owned())));
}

#[test]
fn the_record_rounds_minutes_up() {
    let now = datetime!(2026-12-08 17:00:30 UTC);
    let r = record(now, now.unix_timestamp() + 14 * 60 + 1, "17:15");
    assert_eq!(r.title, "Server mode · ends in 15 min");
    assert_eq!(r.body, "Mac sleeps at 17:15 — tap to give it more time");
    assert_eq!(r.time, "2026-12-08T17:00:30Z");
}

#[test]
fn stopped_and_not_ready_are_in_the_catalog_on_by_default() {
    let stopped = settings::kind("server-mode", STOPPED).unwrap();
    assert_eq!(stopped.label, "Server mode stopped");
    assert!(stopped.default && !stopped.sound, "stopped is quiet");
    let not_ready = settings::kind("server-mode", NOT_READY).unwrap();
    assert_eq!(not_ready.label, "Server mode started with problems");
    assert!(not_ready.default && not_ready.sound);
    for kind in [STOPPED, NOT_READY] {
        assert!(settings::allows(&settings::defaults(), TOOL, kind));
    }
}

#[test]
fn stopped_and_not_ready_share_the_ending_soon_record() {
    let now = datetime!(2026-12-08 17:00:30 UTC);
    let s = stopped(now, "8h00m");
    assert_eq!((s.tool.as_str(), s.kind.as_str()), (TOOL, STOPPED));
    assert_eq!(s.title, "Server mode · stopped");
    assert_eq!(s.body, "Ran for 8h00m — the Mac can sleep again");
    assert_eq!(s.link, "beagle://server-mode");
    let n = not_ready(now, "beagle serve: stopped");
    assert_eq!(n.kind, NOT_READY);
    assert_eq!(n.title, "Server mode · not ready");
    assert_eq!(n.body, "beagle serve: stopped");
    let ending = record(now, now.unix_timestamp() + 600, "17:10");
    for r in [&s, &n] {
        assert_eq!(r.project, ending.project);
        assert_eq!(r.project_title, ending.project_title);
        assert_eq!(r.time, ending.time);
    }
}
