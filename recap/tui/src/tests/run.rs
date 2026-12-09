//! Tests for `run`: `beagle recap done`, and the push a merged PR writes.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use std::path::Path;

use beagle_utils::events::{self, Record};

use super::*;
use crate::model::PrState;
use crate::push::tests::pr;

/// A store with recap `widgets-12` in it, writing events to `<tmp>/events`.
fn store(tmp: &Path) -> (Store, RecapId) {
    let store = Store::new(tmp).with_events(Some(tmp.join("events")));
    let id = RecapId::new("widgets-12").unwrap();
    store.create(&id, &pr("Retry the uploader"), "").unwrap();
    (store, id)
}

fn spool(tmp: &Path) -> Vec<Record> {
    std::fs::read_to_string(events::spool(&tmp.join("events"), push::TOOL))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn done_on_a_written_recap_writes_one_ready_record() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, id) = store(tmp.path());
    std::fs::write(
        store.recap_dir(&id).join("summary.md"),
        "## TL;DR\n\nUploads now retry three times before failing.\n",
    )
    .unwrap();
    let out = done(&store, &id, time::OffsetDateTime::now_utc()).unwrap();
    assert_eq!(
        out,
        "widgets-12: ready — Uploads now retry three times before failing."
    );
    let records = spool(tmp.path());
    assert_eq!(records.len(), 1);
    let r = &records[0];
    assert_eq!(
        (r.kind.as_str(), r.title.as_str()),
        ("ready", "Recap · acme/widgets#12")
    );
    assert_eq!(r.body, "Uploads now retry three times before failing.");
    assert_eq!(r.link, "beagle://recap/widgets-12");
}

#[test]
fn done_refuses_a_missing_or_untouched_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, id) = store(tmp.path());
    let now = time::OffsetDateTime::now_utc();
    let e = done(&store, &id, now).unwrap_err().to_string();
    assert!(e.contains("only headings"), "{e}");
    std::fs::remove_file(store.recap_dir(&id).join("summary.md")).unwrap();
    let e = done(&store, &id, now).unwrap_err().to_string();
    assert!(e.contains("no summary.md"), "{e}");
    assert_eq!(spool(tmp.path()), []);
}

#[test]
fn a_pr_that_merges_pushes_once_and_other_moves_push_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, id) = store(tmp.path());
    assert!(store.set_state(&id, PrState::Draft, None).unwrap());
    assert_eq!(spool(tmp.path()), []);
    assert!(store
        .set_state(&id, PrState::Merged, Some("2026-01-02T00:00:00Z"))
        .unwrap());
    assert!(!store
        .set_state(&id, PrState::Merged, Some("2026-01-02T00:00:00Z"))
        .unwrap());
    // A later `updated` alone rewrites the file but is no new merge.
    assert!(store
        .set_state(&id, PrState::Merged, Some("2026-01-03T00:00:00Z"))
        .unwrap());
    let records = spool(tmp.path());
    assert_eq!(records.len(), 1);
    assert_eq!(
        (records[0].kind.as_str(), records[0].body.as_str()),
        ("pr_closed", "✔ Merged")
    );
}

#[test]
fn a_store_without_an_events_dir_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    let id = RecapId::new("widgets-12").unwrap();
    store.create(&id, &pr("t"), "").unwrap();
    store.set_state(&id, PrState::Closed, None).unwrap();
    assert!(!tmp.path().join("events").exists());
}
