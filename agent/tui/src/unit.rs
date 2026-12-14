//! (Re)registering the agentd launchd unit and proving it came up, over a
//! [`Launchctl`] so tests drive it with a fake.
//!
//! A plain `launchctl kickstart -k` is not enough after `brew upgrade`:
//! launchd can keep the old binary's launch constraint (`needs LWCR update`)
//! and fail every start with exit 78 (`EX_CONFIG`) until the unit is
//! registered again. So `daemon restart` does what `daemon install` does
//! with the plist already on disk:
//!
//! ```text
//! bootout gui/<uid>/com.agentd.daemon   (ignore "not loaded")
//! bootstrap gui/<uid> <plist>           (retried: bootout finishes async)
//! kickstart gui/<uid>/com.agentd.daemon
//! print …  until a pid shows, else fail with launchd's last exit code
//! ```

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

use crate::launchd::{parse_pid, LABEL};

/// Runs `launchctl <args>`: stdout on success, an error naming stderr
/// otherwise.
pub trait Launchctl {
    /// One `launchctl` call.
    fn run(&self, args: &[&str]) -> Result<String>;
    /// Waits `d` between polls (a no-op in tests).
    fn pause(&self, d: Duration);
}

/// `launchd`'s exit code 78: the unit could not be started as configured.
const EX_CONFIG: &str = "78";

/// How many times `bootstrap` is tried after a `bootout`.
const BOOTSTRAP_TRIES: u32 = 3;

/// `<domain>/com.agentd.daemon`.
#[must_use]
pub fn service(domain: &str) -> String {
    format!("{domain}/{LABEL}")
}

/// Whether launchd has the unit loaded.
pub fn loaded(lc: &dyn Launchctl, domain: &str) -> bool {
    lc.run(&["print", &service(domain)]).is_ok()
}

/// Bootout, bootstrap `plist`, kickstart: a fresh registration, so launchd
/// rereads the binary it starts.
///
/// # Errors
/// When `bootstrap` keeps failing.
pub fn reregister(lc: &dyn Launchctl, domain: &str, plist: &Path) -> Result<()> {
    let target = service(domain);
    // Replacing a loaded unit needs a bootout first; "not loaded" is fine.
    let _ = lc.run(&["bootout", &target]);
    let plist = plist.to_string_lossy();
    let mut tries = 0;
    loop {
        tries += 1;
        match lc.run(&["bootstrap", domain, &plist]) {
            Ok(_) => break,
            Err(e) if tries >= BOOTSTRAP_TRIES => return Err(e),
            // `bootout` returns before the old job is gone; bootstrapping
            // over it fails ("Input/output error") for a moment.
            Err(_) => lc.pause(Duration::from_secs(1)),
        }
    }
    let _ = lc.run(&["kickstart", &target]);
    Ok(())
}

/// launchd's `last exit code` for the unit, from `launchctl print`.
#[must_use]
pub fn parse_last_exit(print_output: &str) -> Option<String> {
    print_output.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("last exit code")?.trim_start();
        let value = rest.strip_prefix('=')?.trim();
        Some(value.split(':').next().unwrap_or(value).trim().to_owned())
    })
}

/// Waits up to `timeout` for launchd to report a pid. kickstart can return
/// 0 for a process that dies a moment later, so its exit code alone proves
/// nothing. `ctl` names the command in the hints.
///
/// # Errors
/// When no pid shows in time, with launchd's last exit code and the fix.
pub fn wait_running(lc: &dyn Launchctl, domain: &str, timeout: Duration, ctl: &str) -> Result<u32> {
    let target = service(domain);
    let deadline = Instant::now() + timeout;
    let step = Duration::from_millis(500);
    let mut waited = Duration::ZERO;
    loop {
        let printed = lc.run(&["print", &target]).ok();
        if let Some(pid) = printed.as_deref().and_then(parse_pid) {
            return Ok(pid);
        }
        if waited >= timeout || Instant::now() >= deadline {
            let exit = printed.as_deref().and_then(parse_last_exit);
            bail!("{}", not_up(exit.as_deref(), ctl));
        }
        lc.pause(step);
        waited += step;
    }
}

/// The message for a daemon that did not come up.
fn not_up(last_exit: Option<&str>, ctl: &str) -> String {
    let why = match last_exit {
        Some(EX_CONFIG) => format!(
            " (launchd: last exit code 78, EX_CONFIG — it refused to start the binary; \
             `{ctl} daemon install` rewrites and reloads the unit)"
        ),
        Some(code) => format!(" (launchd: last exit code {code})"),
        None => String::new(),
    };
    format!(
        "agentd did not come up{why} — runs will sit Pending. \
         Check ~/Library/Logs/agentd/agentd.err.log, then `{ctl} daemon install`"
    )
}

#[cfg(test)]
#[path = "tests/unit.rs"]
mod tests;
