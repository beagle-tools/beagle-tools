//! Whether the macOS application firewall lets the phone reach `beagle
//! serve` (`beagle doctor`, `beagle server-mode`).
//!
//! The firewall allows incoming connections per program, by path and code
//! signature. An unsigned or ad-hoc signed `beagle` is a new program after
//! every upgrade (Homebrew installs each version in its own Cellar folder),
//! so until someone clicks Allow on macOS's prompt the firewall silently
//! drops every connection to it: serve listens, the phone times out.
//!
//! ```text
//! socketfilterfw --getglobalstate   off ──▶ nothing to check
//! socketfilterfw --listapps         serve's binary (resolved path):
//!                                     Allow ──▶ fine
//!                                     Block ──▶ blocked
//!                                     absent ──▶ not allowed yet
//!                                   other `…/beagle` paths that are gone ──▶ stale
//! ```
//!
//! `socketfilterfw --getappblocked` is not used: it answers "permitted"
//! for a program with no entry at all, while its connections time out.
//! Adding an entry from the command line (`--add`) needs root and is
//! refused on MDM-managed Macs, so the fix is always the prompt.
//!
//! [`problems`] is pure; [`gather`] runs the (read-only, rootless) probes.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The macOS firewall's command-line tool.
const SOCKETFILTERFW: &str = "/usr/libexec/ApplicationFirewall/socketfilterfw";

/// How long each probe may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the user removes or allows programs by hand.
const SETTINGS: &str = "System Settings → Network → Firewall → Options";

/// One thing the firewall does to `beagle serve`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Connections to serve's binary are dropped; the text names the fix.
    Blocks(String),
    /// Entries for `beagle` builds that no longer exist; harmless clutter.
    Stale(String),
}

impl Problem {
    /// The line for a person.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Blocks(s) | Self::Stale(s) => s,
        }
    }
}

/// `socketfilterfw --getglobalstate`'s answer: `None` if unrecognised.
#[must_use]
pub fn enabled(output: &str) -> Option<bool> {
    if output.contains("State = 0") || output.contains("disabled") {
        Some(false)
    } else if output.contains("enabled") {
        Some(true)
    } else {
        None
    }
}

/// `socketfilterfw --listapps`'s entries: each program's path and whether
/// it may accept incoming connections.
///
/// ```text
/// 1 : /opt/homebrew/Cellar/beagle/0.35.0/bin/beagle
///              (Allow incoming connections)
/// ```
#[must_use]
pub fn entries(listapps: &str) -> Vec<(PathBuf, bool)> {
    let mut found = Vec::new();
    let mut path: Option<PathBuf> = None;
    for line in listapps.lines() {
        let line = line.trim();
        if let Some((n, p)) = line.split_once(" : ") {
            if n.trim().parse::<u32>().is_ok() {
                path = Some(PathBuf::from(p.trim()));
                continue;
            }
        }
        if let Some(p) = path.take() {
            if line.contains("Allow incoming") {
                found.push((p, true));
            } else if line.contains("Block incoming") {
                found.push((p, false));
            } else {
                path = Some(p);
            }
        }
    }
    found
}

/// What the firewall does to `binary` (serve's program, resolved through
/// symlinks), from the two probes' output. `None` output means "could not
/// tell": no problem. `exists` says whether a listed path is still there.
#[must_use]
pub fn problems(
    state: Option<&str>,
    listapps: Option<&str>,
    binary: &Path,
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<Problem> {
    let (Some(true), Some(listapps)) = (state.and_then(enabled), listapps) else {
        return Vec::new();
    };
    let entries = entries(listapps);
    let mut found = Vec::new();
    match entries.iter().find(|(p, _)| p == binary) {
        Some((_, true)) => {}
        Some((_, false)) => found.push(Problem::Blocks(format!(
            "the macOS firewall blocks incoming connections to {} — allow it in {SETTINGS}",
            binary.display()
        ))),
        None => found.push(Problem::Blocks(format!(
            "the macOS firewall hasn't allowed this beagle version ({}), so the phone can't \
             connect — run `beagle serve install` in a terminal and click Allow on macOS's prompt",
            binary.display()
        ))),
    }
    let gone = entries
        .iter()
        .filter(|(p, _)| p != binary && p.ends_with("bin/beagle") && !exists(p))
        .count();
    if gone > 0 {
        found.push(Problem::Stale(format!(
            "the macOS firewall still lists {gone} beagle version{} that no longer exist — \
             remove them in {SETTINGS}",
            if gone == 1 { "" } else { "s" }
        )));
    }
    found
}

/// What the firewall does to `binary` on this Mac. Nothing off macOS.
#[must_use]
pub fn gather(binary: &Path) -> Vec<Problem> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    probe(
        &|arg| crate::exposure::probe_stdout(SOCKETFILTERFW, &[arg], PROBE_TIMEOUT),
        binary,
    )
}

/// [`problems`] for `binary` (resolved through symlinks), asking
/// `socketfilterfw` through `run` (its stdout for one argument).
fn probe(run: &dyn Fn(&str) -> Option<String>, binary: &Path) -> Vec<Problem> {
    let binary = std::fs::canonicalize(binary).unwrap_or_else(|_| binary.to_path_buf());
    problems(
        run("--getglobalstate").as_deref(),
        run("--listapps").as_deref(),
        &binary,
        &|p| p.exists(),
    )
}

#[cfg(test)]
#[path = "firewall/tests.rs"]
mod tests;
