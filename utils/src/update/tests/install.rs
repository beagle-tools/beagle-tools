//! Tests for the download → verify → swap pipeline (`update::install`).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::path::PathBuf;

use super::*;

const COMPANIONS: &[&str] = &["tool-daemon"];

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// End-to-end install over `file://` URLs: build a fake release tarball
/// with a real checksum, install it over a fake current binary, and check
/// the swap happened with no staging file left behind.
#[test]
fn install_verifies_checksum_extracts_and_swaps_the_binary() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (tarball, sha_file) = fake_release(tmp.path(), b"#!/bin/sh\necho new\n");

    let exe = tmp.path().join("bin").join("tool");
    fs::create_dir_all(exe.parent().unwrap()).expect("bin dir");
    fs::write(&exe, "old-binary").expect("old binary");

    install(
        &file_url(&tarball),
        &file_url(&sha_file),
        &exe,
        "tool",
        COMPANIONS,
    )
    .expect("install succeeds");

    assert_eq!(fs::read(&exe).expect("read"), b"#!/bin/sh\necho new\n");
    assert!(
        !exe.parent().unwrap().join(".tool.update").exists(),
        "no staging file left behind"
    );
}

#[test]
fn sha_lines_parse_and_reject_non_digests() {
    let line = format!("{}  tool-x.tar.gz\n", "ab".repeat(32));
    assert_eq!(parse_sha(&line), Some("ab".repeat(32)));
    assert_eq!(
        parse_sha("ABCD".repeat(16).as_str()).as_deref(),
        Some("abcd".repeat(16).as_str())
    );
    assert_eq!(parse_sha("not-a-digest file"), None);
    assert_eq!(parse_sha(""), None);
}

#[test]
fn install_refuses_a_tampered_tarball() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (tarball, sha_file) = fake_release(tmp.path(), b"legit");
    // Corrupt the tarball after the checksum was published.
    fs::write(&tarball, "tampered bytes").expect("tamper");

    let exe = tmp.path().join("tool");
    fs::write(&exe, "old-binary").expect("old binary");

    let err = install(
        &file_url(&tarball),
        &file_url(&sha_file),
        &exe,
        "tool",
        COMPANIONS,
    )
    .expect_err("checksum mismatch must fail the install");
    assert!(matches!(err, Error::ChecksumMismatch { .. }), "{err}");
    assert_eq!(fs::read(&exe).expect("read"), b"old-binary", "untouched");
}

#[test]
fn install_fails_when_the_tarball_lacks_the_binary() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (tarball, sha_file) = fake_release(tmp.path(), b"x");
    let exe = tmp.path().join("other");
    fs::write(&exe, "old").expect("old binary");

    let err = install(
        &file_url(&tarball),
        &file_url(&sha_file),
        &exe,
        "other",
        &[],
    )
    .expect_err("no `other` in the tarball");
    assert!(err.to_string().contains("no `other` binary"), "{err}");
    assert_eq!(fs::read(&exe).expect("read"), b"old");
}

#[test]
fn install_also_swaps_an_installed_companion() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (tarball, sha_file) = fake_release(tmp.path(), b"new-cli");
    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).expect("bin dir");
    fs::write(bin.join("tool"), "old-cli").expect("old cli");
    fs::write(bin.join("tool-daemon"), "old-daemon").expect("old daemon");

    install(
        &file_url(&tarball),
        &file_url(&sha_file),
        &bin.join("tool"),
        "tool",
        COMPANIONS,
    )
    .expect("install succeeds");

    assert_eq!(fs::read(bin.join("tool")).expect("cli"), b"new-cli");
    assert_eq!(
        fs::read(bin.join("tool-daemon")).expect("daemon"),
        b"new-daemon"
    );
}

#[test]
fn install_leaves_a_companion_alone_when_it_is_not_installed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (tarball, sha_file) = fake_release(tmp.path(), b"new-cli");
    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).expect("bin dir");
    fs::write(bin.join("tool"), "old-cli").expect("old cli");

    install(
        &file_url(&tarball),
        &file_url(&sha_file),
        &bin.join("tool"),
        "tool",
        COMPANIONS,
    )
    .expect("install succeeds");
    assert!(!bin.join("tool-daemon").exists(), "not created");
}

/// Builds a tarball whose root holds `tool` and `tool-daemon`, with a
/// matching `.sha256` — the release contract layout.
fn fake_release(dir: &Path, binary: &[u8]) -> (PathBuf, PathBuf) {
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).expect("pkg dir");
    fs::write(pkg.join("tool"), binary).expect("binary");
    fs::write(pkg.join("tool-daemon"), "new-daemon").expect("daemon");

    let asset = "tool-test-target.tar.gz";
    let tarball = dir.join(asset);
    let status = Command::new("tar")
        .args([
            "-czf",
            &tarball.to_string_lossy(),
            "-C",
            &pkg.to_string_lossy(),
            "tool",
            "tool-daemon",
        ])
        .status()
        .expect("tar available");
    assert!(status.success(), "tar failed");

    let digest = sha256_of(&tarball).expect("digest");
    let sha_file = dir.join(format!("{asset}.sha256"));
    fs::write(&sha_file, format!("{digest}  {asset}\n")).expect("sha file");
    (tarball, sha_file)
}

#[test]
fn a_missing_download_fails_with_curls_message() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let gone = tmp.path().join("gone.tar.gz");
    let exe = tmp.path().join("tool");
    fs::write(&exe, "old").expect("old binary");
    let err = install(&file_url(&gone), &file_url(&gone), &exe, "tool", &[]).unwrap_err();
    let Error::Tool { tool, message } = err else {
        panic!("expected a curl error, got {err:?}");
    };
    assert_eq!(tool, "curl");
    assert_ne!(message, "");
    assert_eq!(fs::read(&exe).expect("read"), b"old");
}

#[test]
fn a_checksum_file_without_a_digest_is_refused() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (tarball, sha_file) = fake_release(tmp.path(), b"new");
    fs::write(&sha_file, "not a digest\n").expect("garble");
    let exe = tmp.path().join("tool");
    let err = install(&file_url(&tarball), &file_url(&sha_file), &exe, "tool", &[]).unwrap_err();
    assert!(
        matches!(&err, Error::Tool { tool: "sha256", message } if message.contains("does not contain a sha256")),
        "{err:?}"
    );
}

#[test]
fn a_tarball_tar_cannot_read_fails_in_tar() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let tarball = tmp.path().join("bad.tar.gz");
    fs::write(&tarball, "not gzip").expect("bad tarball");
    let digest = sha256_of(&tarball).expect("digest");
    let sha_file = tmp.path().join("bad.tar.gz.sha256");
    fs::write(&sha_file, format!("{digest}  bad.tar.gz\n")).expect("sha");
    let exe = tmp.path().join("tool");
    let err = install(&file_url(&tarball), &file_url(&sha_file), &exe, "tool", &[]).unwrap_err();
    assert!(matches!(err, Error::Tool { tool: "tar", .. }), "{err:?}");
    assert!(!exe.exists());
}

#[test]
fn a_failed_swap_names_the_destination_and_cleans_up() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let new = tmp.path().join("new");
    fs::write(&new, "new").expect("new");
    // A non-empty directory where the binary should go: the rename fails.
    let dest = tmp.path().join("tool");
    fs::create_dir_all(dest.join("inside")).expect("dir");
    let err = swap_in(&new, &dest).unwrap_err();
    assert!(
        matches!(&err, Error::Io { path, .. } if *path == dest),
        "{err:?}"
    );
    assert!(!tmp.path().join(".tool.update").exists());
}

#[test]
fn curl_failures_say_what_to_do() {
    use std::io::{Error as IoError, ErrorKind};
    let say = |e: IoError| curl_error(&e).to_string();
    assert_eq!(
        say(IoError::from(ErrorKind::NotFound)),
        "curl: curl not found on PATH; install curl to update"
    );
    assert!(say(IoError::new(ErrorKind::TimedOut, "timed out")).ends_with("is GitHub reachable?"));
    assert_eq!(say(IoError::other("boom")), "curl: boom");
}

#[test]
fn the_checksum_tool_is_the_first_that_exists() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let file = tmp.path().join("f");
    fs::write(&file, "x").expect("file");
    let none: &[&str] = &[];
    // Neither tool installed.
    let err = sha256_with(&file, &[("beagle-no-such-sum", none)]).unwrap_err();
    assert!(
        err.to_string().contains("neither shasum nor sha256sum"),
        "{err}"
    );
    // A tool that fails: its stderr is the message.
    let gone = tmp.path().join("gone");
    let err = sha256_with(
        &gone,
        &[("beagle-no-such-sum", none), ("shasum", &["-a", "256"])],
    )
    .unwrap_err();
    assert!(
        matches!(&err, Error::Tool { tool: "sha256", message } if !message.is_empty()),
        "{err:?}"
    );
    // A tool that can't be started for another reason.
    let not_exec = tmp.path().join("not-exec");
    fs::write(&not_exec, "plain file").expect("file");
    let err = sha256_with(&file, &[(&not_exec.to_string_lossy(), none)]).unwrap_err();
    assert!(matches!(err, Error::Tool { tool: "sha256", .. }), "{err:?}");
    // A tool that prints no digest.
    let err = sha256_with(&file, &[("echo", none)]).unwrap_err();
    assert!(err.to_string().contains("no digest"), "{err}");
}

#[test]
fn a_local_tool_that_is_missing_or_fails_is_an_error() {
    let err = run_tool("beagle-no-such-tool", &[]).unwrap_err();
    assert!(
        matches!(
            err,
            Error::Tool {
                tool: "beagle-no-such-tool",
                ..
            }
        ),
        "{err:?}"
    );
    let err = run_tool("tar", &["-xzf", "/beagle/no/such.tar.gz"]).unwrap_err();
    assert!(
        matches!(&err, Error::Tool { tool: "tar", message } if !message.is_empty()),
        "{err:?}"
    );
}
