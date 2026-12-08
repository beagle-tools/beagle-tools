// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use beagle_utils::events::append;
use time::OffsetDateTime;

use super::*;
use crate::push::emit::{self, Emit};

fn write(dir: &Path, session: &str, kind: &str, body: &str) -> Record {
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
        OffsetDateTime::UNIX_EPOCH,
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
