//! Tests for `watch`: a real watcher on a tempdir, and `drain` over a
//! plain channel.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use std::sync::mpsc;
use std::time::Duration;

use super::*;

#[test]
fn drain_reports_whether_anything_arrived_and_empties_the_channel() {
    let (tx, rx) = mpsc::channel::<()>();
    assert!(!drain(&rx));
    tx.send(()).unwrap();
    tx.send(()).unwrap();
    assert!(drain(&rx));
    assert!(!drain(&rx));
    drop(tx);
    assert!(!drain(&rx));
}

#[test]
fn a_write_under_the_watched_dir_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (_watcher, rx) = watch_dir(dir.path()).unwrap();
    std::fs::write(dir.path().join("note.md"), "hello").unwrap();
    // Blocks on the channel (no sleep) until the watcher reports the write.
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
}

#[test]
fn watching_a_missing_dir_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(watch_dir(&dir.path().join("missing")).is_err());
}
