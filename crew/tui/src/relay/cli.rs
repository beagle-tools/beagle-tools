//! `beagle crew hook prompt` and `beagle crew relay check <code>`.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write;

use super::ledger::{self, Outcome};
use crate::cli::Command;
use crate::state::StateDir;

/// A relay command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relay {
    /// `hook prompt`: Claude Code's prompt hook in the manager chat.
    Hook,
    /// `relay check <code>`: what happened to the answers sent with it.
    Check {
        /// The code.
        code: String,
    },
}

/// Parses `hook …` or `relay …` (`verb` is which, `rest` what follows).
pub(crate) fn parse(verb: &str, rest: &[OsString]) -> Result<Command, String> {
    let words: Vec<String> = rest
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match (verb, words.as_slice()) {
        ("hook", [w]) if w == "prompt" => Ok(Command::Relay(Relay::Hook)),
        ("relay", [w, code]) if w == "check" => Ok(Command::Relay(Relay::Check {
            code: code.to_ascii_lowercase(),
        })),
        ("hook", _) => Err("hook: expected `hook prompt`".to_owned()),
        _ => Err("relay: expected `relay check <code>`".to_owned()),
    }
}

/// `relay check <code>`: one line per ledger line with `code`, oldest
/// first. Words show only for a relay that was sent. Exit 1 when there
/// are none.
pub(crate) fn check(state: &StateDir, code: &str, out: &mut dyn Write) -> bool {
    let lines: Vec<_> = ledger::read(state)
        .into_iter()
        .filter(|e| e.code.as_deref() == Some(code))
        .collect();
    if lines.is_empty() {
        let _ = writeln!(out, "no answers with code {code}");
        return false;
    }
    for e in lines {
        let outcome = serde_json::to_value(e.outcome)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let mut line = format!(
            "{} {outcome} {} {} sha256={}",
            e.at,
            e.project.as_deref().unwrap_or("-"),
            e.task.as_deref().unwrap_or("-"),
            e.sha256.get(..12).unwrap_or_default()
        );
        if let Some(r) = &e.reason {
            let _ = write!(line, " ({r})");
        }
        if e.outcome == Outcome::Sent {
            if let Some(a) = &e.answer {
                let _ = write!(line, ": \"{a}\"");
            }
        }
        let _ = writeln!(out, "{}", crate::names::clean(&line, 2000));
    }
    true
}
