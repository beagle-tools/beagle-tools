// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use super::*;

#[test]
fn targets_are_exact_matches() {
    assert_eq!(exact_target("agentd-abc"), "=agentd-abc");
}

#[test]
fn command_resolves_with_augmented_path() {
    let cmd = command();
    let path = cmd
        .get_envs()
        .find(|(k, _)| *k == std::ffi::OsStr::new("PATH"))
        .and_then(|(_, v)| v);
    assert!(path.is_some_and(|p| p.to_string_lossy().contains("/opt/homebrew/bin")));
}

#[test]
fn a_missing_tmux_is_spawned_by_its_bare_name() {
    assert_eq!(program(None), PathBuf::from("tmux"));
    let found = PathBuf::from("/opt/x/tmux");
    assert_eq!(program(Some(found.clone())), found);
}

/// A fake tmux script (run through `sh`, so it is never exec'd while
/// another test's fork could still hold it open for writing): logs its arguments to `calls`, then answers `has-session`
/// with `has` and `kill-session` with `kill` (exit codes), printing
/// `refused` on stderr when kill fails.
fn fake(dir: &Path, has: u8, kill: u8) -> PathBuf {
    let path = dir.join("tmux");
    let calls = dir.join("calls");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$1\" in\n  has-session) exit {has} ;;\n  kill-session) echo refused >&2; exit {kill} ;;\nesac\n",
            calls.display()
        ),
    )
    .unwrap();
    path
}

/// `sh <script>`: the fake as a tmux command.
fn sh(script: &Path) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg(script);
    cmd
}

fn calls(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("calls")).unwrap()
}

#[test]
fn sessions_are_asked_for_by_exact_name() {
    let dir = tempfile::tempdir().unwrap();
    let bin = fake(dir.path(), 0, 0);
    let tmux = || sh(&bin);
    assert!(has_session_with(&tmux, "agentd-ab").unwrap());
    kill_session_with(&tmux, "agentd-ab").unwrap();
    assert_eq!(
        calls(dir.path()),
        "has-session -t =agentd-ab\nkill-session -t =agentd-ab\n"
    );
}

#[test]
fn a_session_that_is_already_gone_is_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let bin = fake(dir.path(), 1, 1);
    let tmux = || sh(&bin);
    assert!(!has_session_with(&tmux, "gone").unwrap());
    kill_session_with(&tmux, "gone").unwrap();
}

#[test]
fn a_session_that_survives_the_kill_is_an_error_with_tmux_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let bin = fake(dir.path(), 0, 1);
    let tmux = || sh(&bin);
    let err = kill_session_with(&tmux, "stuck").unwrap_err();
    assert_eq!(err.to_string(), "tmux kill-session failed: refused");
}

#[test]
fn a_tmux_that_cannot_be_spawned_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-tmux");
    let tmux = || Command::new(&missing);
    assert!(matches!(
        has_session_with(&tmux, "x"),
        Err(CoreError::Io { .. })
    ));
    assert!(matches!(
        kill_session_with(&tmux, "x"),
        Err(CoreError::Io { .. })
    ));
}
