// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use time::macros::datetime;

use super::*;

fn rex(kind: &str) -> Emit {
    Emit {
        tool: "rex".into(),
        kind: kind.into(),
        project: "session:01a251ad".into(),
        project_title: "api".into(),
        ..Emit::default()
    }
}

#[test]
fn omitted_text_gets_the_defaults() {
    let r = record(rex("done"), datetime!(2026-12-08 10:00:00.5 UTC)).unwrap();
    assert_eq!(r.v, 1);
    assert_eq!(r.tool, "rex");
    assert_eq!(r.time, "2026-12-08T10:00:00Z");
    assert_eq!(r.title, "Rex · api");
    assert_eq!(r.subtitle, "✔ Done");
    assert_eq!(r.link, "beagle://rex/sessions/session%3A01a251ad");
    assert_eq!((r.task, r.task_title, r.rex), (None, None, None));
    assert_eq!(r.id.len(), 36);
}

#[test]
fn given_text_and_rex_details_are_kept() {
    let e = Emit {
        task_title: Some("tests".into()),
        title: Some("Custom".into()),
        subtitle: Some("Sub".into()),
        link: Some("beagle://rex".into()),
        body: "\x1b[31mfailed\x1b[0m\r\n".into(),
        rex_block: Some("block:01a2".into()),
        rex_host: Some(" ".into()),
        ..rex("blocked")
    };
    let r = record(e, OffsetDateTime::UNIX_EPOCH).unwrap();
    assert_eq!(r.task_title.as_deref(), Some("tests"));
    assert_eq!((r.title.as_str(), r.subtitle.as_str()), ("Custom", "Sub"));
    assert_eq!(r.link, "beagle://rex");
    assert_eq!(r.body, "failed");
    assert_eq!(
        r.rex,
        Some(Rex {
            block: Some("block:01a2".into()),
            host: None
        })
    );
}

#[test]
fn the_title_falls_back_to_the_session_id() {
    let e = Emit {
        project_title: String::new(),
        ..rex("blocked")
    };
    let r = record(e, OffsetDateTime::UNIX_EPOCH).unwrap();
    assert_eq!(r.title, "Rex · session:01a251ad");
}

#[test]
fn unknown_tools_kinds_and_misplaced_details_are_refused() {
    let err = record(rex("nope"), OffsetDateTime::UNIX_EPOCH).unwrap_err();
    assert_eq!(
        err,
        r#"unknown rex kind "nope" (one of: blocked, done, notification, working)"#
    );
    let e = Emit {
        tool: "widgets".into(),
        ..rex("done")
    };
    assert!(record(e, OffsetDateTime::UNIX_EPOCH)
        .unwrap_err()
        .starts_with("unknown tool \"widgets\""));
    let e = Emit {
        project: " ".into(),
        ..rex("done")
    };
    assert!(record(e, OffsetDateTime::UNIX_EPOCH).is_err());
    let e = Emit {
        tool: "scout".into(),
        kind: "blocked".into(),
        rex_host: Some("laptop".into()),
        ..rex("done")
    };
    assert!(record(e, OffsetDateTime::UNIX_EPOCH).is_err());
}

#[test]
fn other_catalog_tools_get_generic_defaults() {
    let e = Emit {
        tool: "scout".into(),
        kind: "blocked".into(),
        project: "p".into(),
        project_title: "P".into(),
        ..Emit::default()
    };
    let r = record(e, OffsetDateTime::UNIX_EPOCH).unwrap();
    assert_eq!(r.title, "Scout · P");
    assert_eq!(r.subtitle, "A task is blocked (needs you)");
    assert_eq!(r.link, "beagle://scout/projects/p");
}
