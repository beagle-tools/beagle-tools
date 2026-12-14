//! Restarting an installed service onto a new binary (after `beagle update`).

use super::systemd::systemd_restart_if_active;
use super::{dispatch, gui_domain, launchctl, launchd_start, LABEL};

/// After `beagle update`: restarts the service onto the new binary when it
/// is loaded (launchd) or active (systemd): what it did, or an empty
/// message when there was nothing to restart.
///
/// # Errors
/// Returns a message if the service manager fails.
pub fn restart_if_loaded() -> Result<String, String> {
    match dispatch(
        "restart",
        launchd_restart_if_loaded,
        systemd_restart_if_active,
    ) {
        Err(_) if !cfg!(any(target_os = "macos", target_os = "linux")) => Ok(String::new()),
        done => done,
    }
}

fn launchd_restart_if_loaded() -> Result<String, String> {
    match launchctl(&["print", &format!("{}/{LABEL}", gui_domain()?)]) {
        Ok(()) => launchd_start(),
        Err(_) => Ok(String::new()),
    }
}
