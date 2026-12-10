//! Tests for `net <id>`: parsing and printing the access log, against a
//! sample log (`testdata/proxy-access.log`, in squid's `beagle` format).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs::{self, OpenOptions};
use std::io::{self, Write};

use super::watch::{header, human, tail, Entry, Options};

const SAMPLE: &str = include_str!("testdata/proxy-access.log");

const ROWS: Options = Options {
    follow: false,
    json: false,
};

fn printed(path: &std::path::Path, opts: Options) -> String {
    let mut out = Vec::new();
    tail(path, opts, &mut out, &mut || false).unwrap();
    String::from_utf8(out).unwrap()
}

fn sample_file() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy-access.log");
    fs::write(&path, SAMPLE).unwrap();
    (dir, path)
}

#[test]
fn entries_read_allowed_and_denied_from_squids_result() {
    let lines: Vec<&str> = SAMPLE.lines().collect();
    let tunnel = Entry::parse(lines[0]).unwrap();
    assert!(tunnel.allowed());
    let row = tunnel.row();
    for part in [
        "2026-12-10T15:04:01Z",
        "CONNECT",
        "api.github.com",
        "200",
        "812 B",
        "5.2 KiB",
        "allowed",
    ] {
        assert!(row.contains(part), "{part} missing from {row}");
    }
    // Port 443 isn't shown; any other port is.
    assert!(!row.contains(":443"));
    let denied = Entry::parse(lines[2]).unwrap();
    assert!(!denied.allowed());
    assert!(denied.row().contains("example.com:80"));
    assert!(denied.row().ends_with("DENIED"));
    // squid's `-` port, `000` status and empty host don't break the row.
    let odd = Entry::parse(lines[3]).unwrap();
    assert!(odd.row().contains("000"), "{}", odd.row());
    assert!(Entry::parse(lines[4]).is_none());
    assert!(Entry::parse("[1, 2]").is_none());
}

#[test]
fn rows_line_up_under_the_header() {
    let (_dir, path) = sample_file();
    let text = printed(&path, ROWS);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], header());
    assert_eq!(lines.len(), 7, "{text}");
    let verdict = header().find("VERDICT").unwrap();
    for row in [lines[1], lines[2], lines[6]] {
        let at = row.find("allowed").or_else(|| row.find("DENIED")).unwrap();
        assert_eq!(at, verdict, "{row}");
    }
    assert_eq!(lines[5], "? not json at all");
    assert!(lines[6].contains("3.0 MiB"), "{}", lines[6]);
}

#[test]
fn json_mode_adds_allowed_and_keeps_the_fields() {
    let (_dir, path) = sample_file();
    let text = printed(
        &path,
        Options {
            follow: false,
            json: true,
        },
    );
    let values: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(values.len(), 6, "no header in JSON mode: {text}");
    assert_eq!(values[0]["allowed"], true);
    assert_eq!(values[0]["host"], "api.github.com");
    assert_eq!(values[0]["port"], "443");
    assert_eq!(values[1]["allowed"], false);
    assert_eq!(values[4]["unparsed"], "not json at all");
}

#[test]
fn bytes_are_human_sized() {
    assert_eq!(human(0), "0 B");
    assert_eq!(human(1023), "1023 B");
    assert_eq!(human(1536), "1.5 KiB");
    assert_eq!(human(5 * 1024 * 1024 * 1024), "5.0 GiB");
}

#[test]
fn without_follow_a_missing_log_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let mut out = Vec::new();
    let e = tail(&dir.path().join("none.log"), ROWS, &mut out, &mut || true).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
}

#[test]
fn follow_waits_for_the_log_then_prints_new_lines_once_complete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy-access.log");
    let lines: Vec<&str> = SAMPLE.lines().collect();
    let mut polls = 0;
    let mut out = Vec::new();
    let mut wait = || {
        polls += 1;
        match polls {
            // The log doesn't exist yet on the first poll.
            1 => fs::write(&path, format!("{}\n", lines[0])).unwrap(),
            // Half a line: held back until its newline arrives.
            2 => append(&path, &lines[1][..40]),
            3 => append(&path, &format!("{}\n", &lines[1][40..])),
            // Truncated (a new log): read from the start again.
            4 => fs::write(&path, format!("{}\n", lines[5])).unwrap(),
            _ => return false,
        }
        true
    };
    tail(
        &path,
        Options {
            follow: true,
            json: true,
        },
        &mut out,
        &mut wait,
    )
    .unwrap();
    let hosts: Vec<String> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["host"].to_string())
        .collect();
    assert_eq!(
        hosts,
        [
            "\"api.github.com\"",
            "\"example.com\"",
            "\"registry.npmjs.org\""
        ]
    );
}

#[test]
fn a_closed_output_stops_the_tail() {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (_dir, path) = sample_file();
    let mut polled = false;
    let opts = Options {
        follow: true,
        json: true,
    };
    tail(&path, opts, &mut Closed, &mut || {
        polled = true;
        true
    })
    .unwrap();
    assert!(!polled, "should stop at the first failed write");
}

fn append(path: &std::path::Path, text: &str) {
    let mut f = OpenOptions::new().append(true).open(path).unwrap();
    f.write_all(text.as_bytes()).unwrap();
}
