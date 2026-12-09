//! Tests for `push`: the `ready` record `beagle standup done` writes.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use time::macros::datetime;

use super::*;
use crate::model::{ReportManifest, TicketManifest};

const DATE: &str = "2026-10-27";

fn now() -> OffsetDateTime {
    datetime!(2026-10-27 15:30:05.250 UTC)
}

fn date() -> ReportDate {
    ReportDate::parse(DATE).unwrap()
}

/// A store in `tmp` with the report for [`DATE`] (headline `title`).
fn store_with_report(tmp: &Path, title: Option<&str>) -> Store {
    let store = Store::new(tmp);
    let manifest = ReportManifest {
        title: title.map(str::to_owned),
        since: None,
        created: None,
    };
    store.create_report(date(), &manifest).unwrap();
    store
}

fn ticket(store: &Store, id: &str) {
    let manifest = TicketManifest {
        id: id.to_owned(),
        title: format!("title of {id}"),
        url: None,
        state: Some("In Review".to_owned()),
        systems: Vec::new(),
        prs: Vec::new(),
    };
    store.upsert_ticket(date(), &manifest, false).unwrap();
}

fn write_overview(store: &Store, text: &str) {
    std::fs::write(store.report_dir(date()).join("overview.md"), text).unwrap();
}

#[test]
fn the_catalog_has_one_ready_kind_on_without_sound() {
    let kinds: Vec<_> = CATALOG
        .iter()
        .map(|k| (k.kind, k.label, k.default, k.sound))
        .collect();
    assert_eq!(kinds, [("ready", "Your standup is ready", true, false)]);
}

#[test]
fn a_written_report_pushes_its_date_headline_and_first_line() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store_with_report(tmp.path(), Some("Gateway fix in review"));
    write_overview(
        &store,
        "# Since last standup (Mon 10-26 → Tue 10-27)\n\n\
         The gateway fix is in review.  \nMore detail.\n\n## Threads\n",
    );
    let r = record(&store.load(date()).unwrap(), now());
    assert_eq!((r.tool.as_str(), r.kind.as_str()), ("standup", "ready"));
    assert_eq!(r.v, events::VERSION);
    assert_eq!(r.time, "2026-10-27T15:30:05Z");
    assert_eq!(r.project, DATE);
    assert_eq!(r.project_title, "Gateway fix in review");
    assert_eq!((r.task, r.task_title), (None, None));
    assert_eq!(r.title, "Standup · 2026-10-27");
    assert_eq!(r.subtitle, "Gateway fix in review");
    assert_eq!(r.body, "The gateway fix is in review.");
    assert_eq!(r.link, "beagle://standup/2026-10-27");
    assert!(r.rex.is_none());
}

#[test]
fn an_unwritten_overview_falls_back_to_the_ticket_count() {
    let tmp = tempfile::tempdir().unwrap();
    // The scaffold's overview is only a heading and the placeholder.
    let store = store_with_report(tmp.path(), Some("  "));
    let r = record(&store.load(date()).unwrap(), now());
    assert_eq!(r.body, "No tickets");
    assert_eq!(r.subtitle, "");
    assert_eq!(r.project_title, DATE);

    ticket(&store, "ABC-1");
    assert_eq!(body(&store.load(date()).unwrap()), "1 ticket");
    ticket(&store, "ABC-2");
    write_overview(&store, "## Threads\n\n```text\nart\n```\n");
    assert_eq!(body(&store.load(date()).unwrap()), "2 tickets");
}

#[test]
fn a_long_first_line_is_cut() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store_with_report(tmp.path(), None);
    write_overview(&store, &"x".repeat(MAX_BODY_CHARS + 10));
    let b = body(&store.load(date()).unwrap());
    assert_eq!(b.chars().count(), MAX_BODY_CHARS + 1);
    assert!(b.ends_with('…'));
}

#[test]
fn done_appends_one_line_to_the_standup_spool() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store_with_report(&tmp.path().join("root"), None);
    let dir = tmp.path().join("events");

    let r = done(&store, date(), None, now()).unwrap();
    assert_eq!(r.kind, READY);
    assert!(!dir.exists(), "no dir, no write");

    let r = done(&store, date(), Some(&dir), now()).unwrap();
    let text = std::fs::read_to_string(events::spool(&dir, TOOL)).unwrap();
    let lines: Vec<Record> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines, [r]);
}

#[test]
fn done_without_the_report_fails_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("root"));
    let dir = tmp.path().join("events");
    let err = done(&store, date(), Some(&dir), now()).unwrap_err();
    assert!(matches!(err, crate::Error::NoSuchReport(d) if d == DATE));
    assert!(!dir.exists());
}
