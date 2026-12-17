//! `beagle crew hook prompt`: Claude Code's `UserPromptSubmit` hook in the
//! manager chat. It runs before the manager's model sees the prompt, and
//! before Claude Code writes the prompt to the transcript (seen on claude
//! 2.1.277: the line, with `promptId` = the hook's `prompt_id`, lands right
//! after), so it only notes the prompt; relaying waits for that line.
//!
//! Crew puts the hook on the manager's command line as inline
//! `--settings` JSON ([`settings_json`]): no settings file anyone could
//! edit later.

use std::io::Read;

use serde::Deserialize;
use serde_json::json;

use super::ledger::{self, Entry, Outcome, MAX_ANSWER};
use crate::lead::Crew;
use crate::state::rfc3339;

/// The most of the hook's input crew reads.
const MAX_INPUT: u64 = 1 << 20;

/// How long Claude Code lets the hook run, in seconds.
const TIMEOUT: u32 = 10;

/// The `--settings` value that installs the hook, running `beagle` (crew's
/// pinned binary, which has no characters a shell would read).
pub fn settings_json(beagle: &str) -> String {
    json!({
        "hooks": {
            "UserPromptSubmit": [{
                "hooks": [{
                    "type": "command",
                    "command": format!("{beagle} crew hook prompt"),
                    "timeout": TIMEOUT,
                }]
            }]
        }
    })
    .to_string()
}

/// What Claude Code gives the hook on stdin (the fields crew uses).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Input {
    /// The session the prompt was typed in.
    #[serde(default)]
    pub session_id: String,
    /// Claude Code's id for this prompt.
    #[serde(default)]
    pub prompt_id: String,
    /// The prompt, as typed.
    #[serde(default)]
    pub prompt: String,
}

impl Input {
    /// Reads and parses the hook's input from `r` (at most 1 MiB).
    pub fn read(r: impl Read) -> Result<Self, String> {
        let mut text = String::new();
        r.take(MAX_INPUT)
            .read_to_string(&mut text)
            .map_err(|e| format!("hook input: {e}"))?;
        serde_json::from_str(&text).map_err(|e| format!("hook input: {e}"))
    }
}

impl Crew<'_> {
    /// Notes `input` in the ledger and returns its line; `None` for crew's
    /// own `[crew …]` lines, which arrive as prompts too. Anything about a
    /// code is also audited as `relay.noted`, without the words.
    pub fn note_prompt(&self, input: &Input) -> Result<Option<Entry>, String> {
        if input.prompt.trim_start().starts_with("[crew") {
            return Ok(None);
        }
        let manager = self.state.read_manager()?;
        let now = self.host.now();
        let mut entry = Entry {
            at: rfc3339(now),
            unix: now,
            session_id: input.session_id.clone(),
            prompt_id: input.prompt_id.clone(),
            sha256: crate::prompts::sha256_hex(&input.prompt),
            chars: input.prompt.chars().count(),
            outcome: Outcome::NoCode,
            code: super::leading_code(&input.prompt),
            project: None,
            task: None,
            blocked_at: None,
            answer: None,
            reason: None,
        };
        if manager.is_none_or(|m| m.session_id != input.session_id) {
            entry.outcome = Outcome::NotManager;
        } else if let Some(code) = &entry.code {
            let blocks = super::open_blocks(&self.scout.list()?);
            let mut found = blocks.iter().filter(|b| &b.code == code);
            entry.outcome = match (found.next(), found.next()) {
                (None, _) => Outcome::UnknownCode,
                (Some(_), Some(_)) => Outcome::Ambiguous,
                (Some(b), None) => {
                    entry.project = Some(b.project.clone());
                    entry.task = Some(b.task.clone());
                    entry.blocked_at = Some(b.at.clone());
                    let words = super::answer(&input.prompt);
                    if words.chars().count() > MAX_ANSWER {
                        Outcome::TooLong
                    } else {
                        entry.answer = Some(words.to_owned());
                        Outcome::Pending
                    }
                }
            };
        }
        ledger::append(&self.state, &entry)?;
        if entry.code.is_some() || entry.outcome == Outcome::NotManager {
            self.audit(
                "relay.noted",
                entry.project.as_deref().unwrap_or(""),
                Some(&entry.session_id),
                "ok",
                json!({
                    "outcome": entry.outcome,
                    "code": entry.code,
                    "task": entry.task,
                    "prompt_id": entry.prompt_id,
                    "sha256": entry.sha256,
                }),
            );
        }
        Ok(Some(entry))
    }
}

/// What the manager is told about `entry` before it answers (Claude Code
/// adds it to the prompt as hook context), if anything. `watching`:
/// whether crew's watcher, which does the relaying, is running.
pub fn context(entry: &Entry, watching: bool) -> Option<String> {
    let code = entry.code.as_deref()?;
    let target = format!(
        "{} {}",
        entry.project.as_deref().unwrap_or_default(),
        entry.task.as_deref().unwrap_or_default()
    );
    let text = match entry.outcome {
        Outcome::Pending if watching => format!(
            "crew: this message starts with code {code}, the open block on {target}. Crew \
             relays the user's words after the code to that lead itself within seconds and \
             tells you when it has. Don't pass them on yourself; tell the user crew is \
             relaying them (`beagle crew relay check {code}` shows where it stands)."
        ),
        Outcome::Pending => format!(
            "crew: this message starts with code {code}, the open block on {target}, but \
             crew's watcher (which relays it) is not running, so nothing will be relayed. \
             Tell the user; `beagle crew watch install` starts it."
        ),
        Outcome::UnknownCode => format!(
            "crew: {code} is not the code of any open block (it ended, or a typo), so \
             nothing was relayed. Tell the user, with the open codes from `beagle crew --json`."
        ),
        Outcome::Ambiguous => format!(
            "crew: two open blocks share code {code}, so nothing was relayed. Tell the user \
             to answer in the lead's window this time."
        ),
        Outcome::TooLong => format!(
            "crew: the answer after {code} is longer than {MAX_ANSWER} characters, so nothing \
             was relayed. Ask the user for a shorter answer."
        ),
        _ => return None,
    };
    Some(text)
}

/// Whether crew's watcher wrote its heartbeat in the last two minutes.
pub fn watching(state: &crate::state::StateDir, now: i64) -> bool {
    std::fs::read_to_string(state.root().join("watch.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("heartbeat_unix")?.as_i64())
        .is_some_and(|beat| now - beat < 120)
}

/// The hook's stdout for `context`: Claude Code's JSON shape.
pub fn output(context: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit",
            "additionalContext": context,
        }
    })
    .to_string()
}
