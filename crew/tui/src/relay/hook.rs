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
        let mut entry = Entry {
            at: rfc3339(self.host.now()),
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
