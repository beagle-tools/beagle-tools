//! The dispatcher's gate: `beagle <tool> …` for a tool that is off.
//!
//! A person typing it gets the reason and the way back (exit 1). A hook
//! that runs on every Claude Code tool call gets a quiet exit 0, so an off
//! tool is never noise in someone's session.

use std::ffi::OsString;

use beagle_utils::features::{self, Switches};

/// What the dispatcher does with `beagle <tool> <args>`.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The tool is on (or can't be switched): run it.
    Run,
    /// Off, and started by a hook: exit 0 without a word.
    Quiet,
    /// Off: print this and exit 1.
    Refuse(String),
}

/// The verdict for `beagle <tool> <args>` under `switches`.
#[must_use]
pub fn check(tool: &str, args: &[OsString], switches: &Switches) -> Verdict {
    if switches.is_on(tool) {
        return Verdict::Run;
    }
    let words: Vec<&str> = args.iter().filter_map(|a| a.to_str()).collect();
    if is_hook(tool, &words) {
        return Verdict::Quiet;
    }
    if is_daemon(tool, &words) {
        // TODO(beagle-feature-switches task 04): idle while off (re-check
        // the file every 30 s) instead of running. Refusing here would make
        // launchd's KeepAlive respawn it every 10 s, so it runs until then.
        return Verdict::Run;
    }
    Verdict::Refuse(features::off_message(tool))
}

/// Entry points started by hooks rather than typed: they must never fail
/// or print, or every Claude Code session would show it.
fn is_hook(tool: &str, words: &[&str]) -> bool {
    matches!((tool, words), ("scout", ["hook"]))
}

/// Entry points launchd keeps alive.
fn is_daemon(tool: &str, words: &[&str]) -> bool {
    matches!(
        (tool, words),
        ("agent", ["daemon", "run", ..])
            | ("rca", ["agentd", "run", ..])
            | ("crew", ["watch", "run", ..])
    )
}

/// The line under `beagle help`'s tool list naming the off tools, if any.
#[must_use]
pub fn off_line(switches: &Switches) -> Option<String> {
    let off: Vec<&str> = switches.off().map(|f| f.id).collect();
    (!off.is_empty()).then(|| format!("Off: {} — beagle features", off.join(", ")))
}
