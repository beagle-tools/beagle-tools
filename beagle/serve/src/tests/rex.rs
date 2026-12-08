// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use beagle_utils::events::append;
use time::OffsetDateTime;

use super::*;
use crate::push::emit::{self, Emit};

fn write(dir: &Path, session: &str, kind: &str, body: &str) -> Record {
    write_at(dir, session, kind, body, OffsetDateTime::UNIX_EPOCH)
}

fn write_at(dir: &Path, session: &str, kind: &str, body: &str, at: OffsetDateTime) -> Record {
    let r = emit::record(
        Emit {
            tool: "rex".into(),
            kind: kind.into(),
            project: session.into(),
            project_title: "api".into(),
            task_title: Some("tests".into()),
            body: body.into(),
            ..Emit::default()
        },
        at,
    )
    .unwrap();
    append(dir, &r).unwrap();
    r
}

fn get(dir: &Path, target: &str) -> ApiResult {
    let req = Request::get(target, None);
    let rest: Vec<&str> = req
        .path
        .split('/')
        .filter(|s| !s.is_empty())
        .skip(2)
        .collect();
    route(dir, &rest, &req)
}

#[test]
fn no_spool_is_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let body = get(&dir.path().join("missing"), "/v1/rex/events").unwrap();
    assert_eq!(body, json!({"events": []}));
}

#[test]
fn events_come_newest_first_in_the_documented_shape() {
    let dir = tempfile::tempdir().unwrap();
    let first = write(dir.path(), "session:a", "done", "one");
    write(dir.path(), "session:b", "blocked", "two");
    let body = get(dir.path(), "/v1/rex/events").unwrap();
    let events = body["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["body"], "two");
    assert_eq!(
        events[1],
        json!({
            "id": first.id, "time": "1970-01-01T00:00:00Z", "kind": "done",
            "session": "session:a", "session_name": "api", "tab": "tests",
            "title": "Rex · api", "subtitle": "✔ Done: tests", "body": "one",
        })
    );
}

#[test]
fn the_session_filter_matches_exactly_and_accepts_escapes() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "session:a", "done", "a");
    write(dir.path(), "session:ab", "done", "ab");
    for target in [
        "/v1/rex/events?session=session:a",
        "/v1/rex/events?session=session%3Aa",
    ] {
        let body = get(dir.path(), target).unwrap();
        let events = body["events"].as_array().unwrap();
        assert_eq!(events.len(), 1, "{target}");
        assert_eq!(events[0]["session"], "session:a");
    }
    let none = get(dir.path(), "/v1/rex/events?session=nope").unwrap();
    assert_eq!(none["events"], json!([]));
}

#[test]
fn the_rotated_spool_is_read_too_and_the_answer_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..30 {
        write(dir.path(), "session:a", "done", &format!("old {i}"));
    }
    let path = spool(dir.path(), "rex");
    std::fs::rename(&path, rotated(&path)).unwrap();
    std::fs::write(&path, "not json\n").unwrap();
    for i in 0..30 {
        write(dir.path(), "session:a", "done", &format!("new {i}"));
    }
    let body = get(dir.path(), "/v1/rex/events").unwrap();
    let events = body["events"].as_array().unwrap();
    assert_eq!(events.len(), MAX_EVENTS);
    assert_eq!(events[0]["body"], "new 29");
    assert_eq!(events[29]["body"], "new 0");
    assert_eq!(events[30]["body"], "old 29");
    assert_eq!(events[49]["body"], "old 10");
}

#[test]
fn unknown_paths_are_not_found() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(get(dir.path(), "/v1/rex/nope").unwrap_err().status, 404);
    assert_eq!(percent_decode("a%3Ab%zz%4"), "a:b%zz%4");
}

#[test]
fn sessions_show_the_latest_done_or_blocked_state_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let t = OffsetDateTime::UNIX_EPOCH + Duration::days(30);
    let at = |m: i64| t + Duration::minutes(m);
    write_at(dir.path(), "session:a", "done", "a done", at(1));
    write_at(dir.path(), "session:c", "done", "c done", at(2));
    write_at(dir.path(), "session:b", "blocked", "b asks", at(3));
    write_at(dir.path(), "session:c", "working", "", at(4));
    write_at(dir.path(), "session:a", "notification", "noise", at(5));
    write_at(dir.path(), "session:d", "notification", "only noise", at(6));
    let body = sessions(dir.path(), at(10)).unwrap();
    assert_eq!(
        body,
        json!({"sessions": [
            {"session": "session:b", "session_name": "api", "tab": "tests", "state": "blocked",
             "time": "1970-01-31T00:03:00Z", "title": "Rex · api",
             "subtitle": "■ Needs you: tests", "body": "b asks"},
            {"session": "session:a", "session_name": "api", "tab": "tests", "state": "done",
             "time": "1970-01-31T00:01:00Z", "title": "Rex · api",
             "subtitle": "✔ Done: tests", "body": "a done"},
        ]})
    );
    write_at(dir.path(), "session:c", "done", "c again", at(11));
    let body = sessions(dir.path(), at(12)).unwrap();
    assert_eq!(body["sessions"][0]["session"], "session:c");
    assert_eq!(body["sessions"].as_array().unwrap().len(), 3);
}

#[test]
fn stale_sessions_drop_off_and_no_spool_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let t = OffsetDateTime::UNIX_EPOCH + Duration::days(30);
    write_at(dir.path(), "session:old", "blocked", "", t);
    write_at(
        dir.path(),
        "session:new",
        "done",
        "",
        t + Duration::hours(2),
    );
    let body = sessions(dir.path(), t + MAX_SESSION_AGE + Duration::hours(1)).unwrap();
    let listed = body["sessions"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["session"], "session:new");
    let missing = get(&dir.path().join("missing"), "/v1/rex/sessions").unwrap();
    assert_eq!(missing, json!({"sessions": []}));
}
