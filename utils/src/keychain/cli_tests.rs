//! The pieces around the store's logic: the builder, how an old item's
//! read is judged, `security`'s other exit codes, and running a program the
//! way `security` is run (with a fixture script in its place).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use super::security::{run_program, Ran, Tool, TIMED_OUT};
use super::*;

#[test]
fn the_builder_keeps_what_it_was_given() {
    let k = Keychain::new("beagle.v2", "beagle");
    assert_eq!(k.service(), "beagle.v2");
    assert_eq!(k.legacy, "beagle");
    assert_eq!(
        (k.needs_approval, k.off_macos, k.interactive),
        (NEEDS_APPROVAL, OFF_MACOS, false)
    );
    let k = k
        .needs_approval("run `x auth` again")
        .off_macos("use a file")
        .interactive();
    assert_eq!(
        (k.needs_approval, k.off_macos, k.interactive),
        ("run `x auth` again", "use a file", true)
    );
}

#[test]
fn an_old_items_read_becomes_a_value_nothing_or_a_message() {
    let judge = |read| legacy_outcome(read, "beagle", "store it again");
    assert_eq!(judge(Ok(b"v".to_vec())), Ok(Some("v".to_owned())));
    assert_eq!(
        judge(Ok(vec![0xff])),
        Err("Keychain item beagle is not UTF-8".to_owned())
    );
    assert_eq!(judge(Err((LEGACY_NOT_FOUND, String::new()))), Ok(None));
    assert_eq!(
        judge(Err((INTERACTION_NOT_ALLOWED, String::new()))),
        Err("store it again".to_owned())
    );
    assert_eq!(
        judge(Err((AUTH_FAILED, String::new()))),
        Err("store it again".to_owned())
    );
    assert_eq!(
        judge(Err((-1, "locked".to_owned()))),
        Err("Keychain: locked".to_owned())
    );
}

/// A `security` that exits with `code` for every call.
struct Exits(i32);

impl Tool for Exits {
    fn run(&self, _: &[&str], _: Option<&str>) -> Result<Ran, String> {
        Ok(Ran {
            code: Some(self.0),
            stdout: String::new(),
        })
    }
}

#[allow(clippy::unnecessary_wraps)] // the shape of a legacy reader
fn no_legacy(_: &str, _: &str) -> Result<Option<String>, String> {
    Ok(None)
}

#[test]
fn other_security_exits_are_errors_naming_the_item() {
    let tool = Exits(51);
    let store = Shared {
        service: "beagle.v2",
        legacy: "beagle",
        tool: &tool,
        read_legacy: &no_legacy,
    };
    let e = store.get("token").unwrap_err();
    assert_eq!(
        e,
        "the Keychain could not read beagle.v2/token (security exit Some(51))"
    );
    let e = store.delete("token").unwrap_err();
    assert_eq!(
        e,
        "the Keychain could not delete beagle.v2/token (security exit Some(51))"
    );
    let e = store.set("bad name", "v").unwrap_err();
    assert_eq!(e, "Keychain: bad item name beagle.v2/bad name");
}

/// An executable shell script at `dir/name`.
fn script(dir: &Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

const LONG: Duration = Duration::from_secs(30);

#[test]
fn a_program_gets_its_args_and_stdin_and_reports_stdout_and_exit() {
    let dir = tempfile::tempdir().unwrap();
    let echo = script(dir.path(), "echo", r#"printf '%s|' "$@"; cat; exit 3"#);
    let ran = run_program(&echo, LONG, &["-i", "x y"], Some("line\n")).unwrap();
    assert_eq!(
        ran,
        Ran {
            code: Some(3),
            stdout: "-i|x y|line\n".to_owned()
        }
    );
    let ran = run_program(&echo, LONG, &[], None).unwrap();
    assert_eq!(
        ran,
        Ran {
            code: Some(3),
            stdout: "|".to_owned()
        }
    ); // no args, no stdin
}

#[test]
fn a_program_killed_by_a_signal_has_no_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let killed = script(dir.path(), "killed", "kill -9 $$");
    assert_eq!(run_program(&killed, LONG, &[], None).unwrap().code, None);
}

#[test]
fn a_program_that_does_not_answer_in_time_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let hang = script(dir.path(), "hang", "exec sleep 30");
    assert_eq!(
        run_program(&hang, Duration::ZERO, &[], None),
        Err(TIMED_OUT.to_owned())
    );
}

#[test]
fn a_missing_program_or_a_closed_stdin_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone").to_string_lossy().into_owned();
    let e = run_program(&gone, LONG, &[], None).unwrap_err();
    assert!(
        e.starts_with(&format!("Keychain: could not run {gone}: ")),
        "{e}"
    );
    // Closes its stdin at once: a write bigger than a pipe buffer fails.
    let deaf = script(dir.path(), "deaf", "exec 0<&-; exit 0");
    let e = run_program(&deaf, LONG, &[], Some(&"x".repeat(1 << 20))).unwrap_err();
    assert!(e.starts_with("Keychain: writing to security: "), "{e}");
}

/// A `security` that can't be run at all.
struct Broken;

impl Tool for Broken {
    fn run(&self, _: &[&str], _: Option<&str>) -> Result<Ran, String> {
        Err(TIMED_OUT.to_owned())
    }
}

#[test]
fn a_delete_that_cant_run_security_says_why() {
    let store = Shared {
        service: "beagle.v2",
        legacy: "beagle",
        tool: &Broken,
        read_legacy: &no_legacy,
    };
    assert_eq!(store.delete("token"), Err(TIMED_OUT.to_owned()));
}
