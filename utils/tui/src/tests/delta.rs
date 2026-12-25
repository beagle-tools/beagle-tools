//! Tests for `delta`: fixture `delta` scripts in a tempdir stand in for the
//! real pager.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use super::*;

/// An executable `delta` script with `body` in a fresh tempdir.
fn fake_delta(body: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delta");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (dir, path)
}

#[test]
fn a_delta_that_answers_version_runs() {
    let (_dir, delta) = fake_delta("echo \"delta 0.18.2\"");
    assert!(runs(&delta));
}

#[test]
fn a_failing_or_missing_delta_does_not_run() {
    let (dir, delta) = fake_delta("exit 3");
    assert!(!runs(&delta));
    assert!(!runs(&dir.path().join("missing")));
}

#[test]
fn side_by_side_passes_the_width_and_feeds_the_diff_on_stdin() {
    let (_dir, delta) = fake_delta("echo \"args: $*\"; cat");
    let out = side_by_side_with(&delta, "--- a\n+++ b\n", 120).unwrap();
    assert_eq!(
        out,
        "args: --side-by-side --paging=never --width 120\n--- a\n+++ b\n"
    );
}

#[test]
fn side_by_side_is_at_least_forty_columns() {
    let (_dir, delta) = fake_delta("echo \"$*\"");
    let out = side_by_side_with(&delta, "", 10).unwrap();
    assert!(out.ends_with("--width 40\n"), "{out}");
}

#[test]
fn a_failing_or_missing_delta_gives_no_output() {
    let (dir, delta) = fake_delta("echo partial; exit 1");
    assert_eq!(side_by_side_with(&delta, "diff", 80), None);
    assert_eq!(
        side_by_side_with(&dir.path().join("missing"), "diff", 80),
        None
    );
}
