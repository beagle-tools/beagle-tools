//! The real [`ports`](crate::ports): the `rex` CLI, this machine, and
//! `beagle scout`. Thin: each call is one bounded process or file read.

mod host;
mod rex;
mod sandbox;
mod scout;

pub use host::{ancestors_in, last_prompt_in, trusted_in, valid_sandbox_id, RealHost};
pub use rex::RexCli;
pub use sandbox::{run_from_state_json, started_from_output};
pub use scout::{project_from_list, rows_from_list, ScoutCli};

use std::process::Command;
use std::time::Duration;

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
