//! The real [`ports`](crate::ports): the `rex` CLI, this machine, and
//! `beagle scout`. Thin: each call is one bounded process or file read.

mod gh;
mod host;
mod rex;
mod sandbox;
mod scout;
mod terminal;
mod trust;

pub use gh::logins_in;
pub use host::{ancestors_in, last_prompt_in, valid_sandbox_id, RealHost};
pub use rex::{app_clients, RexCli};
pub use sandbox::{run_from_state_json, started_from_output};
pub use scout::{project_from_list, rows_from_list, ScoutCli};
pub use trust::{folder_trusted_in, main_worktree, trust_in_file, trusted_in};

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// The `beagle` this crew runs as: this process's own executable when it
/// is named `beagle`, at the path that survives a Homebrew upgrade (a
/// `Cellar/<v>/bin/beagle` keg maps to `<prefix>/bin/beagle`). Crew pins
/// its sessions and its own `beagle scout`/`beagle sandbox` calls to it, so
/// a different `beagle` first on someone's `PATH` never runs instead
/// (Claude Code's Bash tool rebuilds `PATH` from the login shell). `None`
/// when this process is not `beagle` (a test binary).
pub fn own_beagle() -> Option<PathBuf> {
    let this = std::env::current_exe().ok()?;
    if this.file_name().and_then(|n| n.to_str()) != Some("beagle") || !this.is_absolute() {
        return None;
    }
    let stable = beagle_utils::paths::stable_exe(&this);
    Some(if stable.is_file() { stable } else { this })
}

/// [`own_beagle`], else `beagle` on `PATH`, else plain `beagle`.
pub(crate) fn beagle_program() -> PathBuf {
    own_beagle()
        .or_else(|| beagle_utils::process::which("beagle"))
        .unwrap_or_else(|| PathBuf::from("beagle"))
}

/// Runs `cmd` bounded by `timeout`: stdout on success, else stderr (or
/// the failure) as the error.
fn run(cmd: &mut Command, timeout: Duration) -> Result<String, String> {
    let shown = format!("{cmd:?}");
    let out = beagle_utils::process::output_with_timeout(cmd, timeout)
        .map_err(|e| format!("{shown}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if err.is_empty() {
            format!("{shown}: {}", out.status)
        } else {
            err
        })
    }
}
