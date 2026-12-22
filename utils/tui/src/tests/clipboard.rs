//! Tests for `clipboard`: the command chain and the OSC 52 fallback, with
//! fixture commands and an in-memory terminal (never the real clipboard).
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use super::*;

/// A terminal whose writes always fail.
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("terminal gone"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn base64_matches_rfc4648_test_vectors() {
    let vectors = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ];
    for (input, expected) in vectors {
        assert_eq!(base64(input.as_bytes()), expected, "input `{input}`");
    }
}

#[test]
fn base64_handles_non_ascii_bytes() {
    assert_eq!(base64("héllo — ✓".as_bytes()), "aMOpbGxvIOKAlCDinJM=");
}

#[test]
fn missing_binary_is_skipped_not_fatal() {
    assert!(!pipe_to(&["definitely-not-a-real-clipboard-tool"], "x"));
    assert!(!pipe_to(&[], "x"));
}

#[test]
fn the_first_working_command_gets_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("clip");
    let script = format!("cat > '{}'", out.display());
    let commands: &[&[&'static str]] = &[&["false"], &["sh", "-c", script.leak()]];
    let mut terminal = Vec::new();
    assert_eq!(copy_with(commands, "hello", &mut terminal).unwrap(), "sh");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "hello");
    assert_eq!(terminal.len(), 0, "OSC 52 is not needed");
}

#[test]
fn osc_52_is_the_fallback_when_no_command_works() {
    let mut terminal = Vec::new();
    let commands: &[&[&'static str]] = &[&["false"], &["definitely-not-a-real-clipboard-tool"]];
    assert_eq!(copy_with(commands, "hi", &mut terminal).unwrap(), "osc 52");
    assert_eq!(terminal, b"\x1b]52;c;aGk=\x07");
}

#[test]
fn a_failing_terminal_is_a_clipboard_error() {
    let err = copy_with(&[], "hi", &mut Broken).unwrap_err();
    assert_eq!(err.tool, "clipboard");
    assert!(
        err.message.contains("OSC 52 failed: terminal gone"),
        "{}",
        err.message
    );
    assert!(Broken.flush().is_ok());
}
