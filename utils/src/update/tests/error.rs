//! Tests for what an update failure says (`update::error`).

use std::error::Error as _;

use super::*;

#[test]
fn every_failure_says_what_went_wrong() {
    let tool = Error::Tool {
        tool: "tar",
        message: "bad header".into(),
    };
    assert_eq!(tool.to_string(), "tar: bad header");
    assert!(tool.source().is_none());

    let parse = Error::ParseReleases("not json".into());
    assert_eq!(
        parse.to_string(),
        "could not parse the releases feed: not json"
    );
    assert!(parse.source().is_none());

    let mismatch = Error::ChecksumMismatch {
        path: "/tmp/r.tar.gz".into(),
        expected: "aa".into(),
        actual: "bb".into(),
    };
    assert_eq!(
        mismatch.to_string(),
        "checksum mismatch for `/tmp/r.tar.gz`: expected aa, got bb"
    );
    assert!(mismatch.source().is_none());

    let target = Error::UnsupportedTarget;
    assert!(target
        .to_string()
        .starts_with("no prebuilt binary for this "));
    assert!(target.source().is_none());
}

#[test]
fn an_io_failure_names_the_path_and_keeps_the_cause() {
    let err = Error::io("/opt/bin/tool", io::Error::other("disk full"));
    assert_eq!(err.to_string(), "i/o error at `/opt/bin/tool`: disk full");
    assert_eq!(
        err.source().map(ToString::to_string).as_deref(),
        Some("disk full")
    );
}
