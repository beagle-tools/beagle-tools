//! The one place every agentd binary talks to tmux about a run's session.
//!
//! Two rules every caller used to re-implement (and some got wrong):
//!
//! - **Exact names.** `tmux -t foo` prefix-matches, so killing run `ab`'s
//!   session could take down `abc`'s. Targets are always `=name`.
//! - **Findable binary.** A Finder-launched app inherits launchd's minimal
//!   PATH, where `/opt/homebrew/bin/tmux` does not exist. The binary is
//!   resolved on [`beagle_utils::process::augmented_path`] and the child gets
//!   that PATH too.

use std::io;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Duration;

use crate::CoreError;

/// A `tmux` command that works from a minimal-PATH parent (launchd, Finder).
///
/// Falls back to the bare name when tmux is nowhere on the augmented PATH,
/// so the spawn error names the program instead of an empty path.
pub fn command() -> Command {
    beagle_utils::process::command(program(beagle_utils::process::which("tmux")))
}

/// The tmux binary found on the augmented PATH, else the bare name.
fn program(found: Option<PathBuf>) -> PathBuf {
    found.unwrap_or(PathBuf::from("tmux"))
}

/// The `-t` target that matches the session named exactly `name` — never a
/// longer name that merely starts with it.
pub fn exact_target(name: &str) -> String {
    format!("={name}")
}

/// Bound on one non-interactive tmux call: tmux answers in milliseconds, so
/// a wedged server must not freeze a TUI or a daemon tick.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Runs a tmux `cmd` (from [`command`]) to completion, bounded by [`TIMEOUT`].
///
/// # Errors
/// A spawn failure, or [`io::ErrorKind::TimedOut`] with tmux killed.
pub fn output(cmd: &mut Command) -> io::Result<Output> {
    beagle_utils::process::output_with_timeout(cmd, TIMEOUT)
}

/// Whether a session with exactly this name exists.
pub fn has_session(name: &str) -> Result<bool, CoreError> {
    has_session_with(&command, name)
}

/// Kill the session named exactly `name`.
///
/// A session that is already gone is not an error — the run ended either
/// way. Fails only when tmux cannot be spawned or the session survives.
pub fn kill_session(name: &str) -> Result<(), CoreError> {
    kill_session_with(&command, name)
}

/// [`has_session`] with the tmux command made by `tmux`.
fn has_session_with(tmux: &dyn Fn() -> Command, name: &str) -> Result<bool, CoreError> {
    let output =
        output(tmux().args(["has-session", "-t", &exact_target(name)])).map_err(spawn_error)?;
    Ok(output.status.success())
}

/// [`kill_session`] with the tmux command made by `tmux`.
fn kill_session_with(tmux: &dyn Fn() -> Command, name: &str) -> Result<(), CoreError> {
    let output =
        output(tmux().args(["kill-session", "-t", &exact_target(name)])).map_err(spawn_error)?;
    if !output.status.success() && has_session_with(tmux, name)? {
        return Err(CoreError::Other(format!(
            "tmux kill-session failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

fn spawn_error(e: io::Error) -> CoreError {
    CoreError::io("tmux", e)
}

#[cfg(test)]
#[path = "tests/tmux.rs"]
mod tests;
