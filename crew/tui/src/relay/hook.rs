//! `beagle crew hook prompt`: Claude Code's `UserPromptSubmit` hook in the
//! manager chat. It runs before the manager's model sees the prompt, and
//! before Claude Code writes the prompt to the transcript (seen on claude
//! 2.1.277: the line, with `promptId` = the hook's `prompt_id`, lands right
//! after), so it only notes the prompt (`route` says which blocks it
//! answers, one ledger line each); relaying waits for that line.
//!
//! Crew puts the hook on the manager's command line as inline
//! `--settings` JSON ([`settings_json`]): no settings file anyone could
//! edit later.

use std::io::Read;

use serde::Deserialize;
use serde_json::json;

use super::ledger::{self, Entry, Outcome, MAX_ANSWER};
use super::route;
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

/// What the hook made of one prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noted {
    /// Its ledger lines: one per block or permission prompt it answers and
    /// one per unknown code, or a single line when it answers nothing.
    pub entries: Vec<Entry>,
    /// Why nothing was relayed although it reads like an answer
    /// ([`route::Routing::problem`]), for the manager.
    pub problem: Option<String>,
}

impl Crew<'_> {
    /// Notes `input` in the ledger and returns its lines; `None` for crew's
    /// own `[crew …]` lines, which arrive as prompts too, even wrapped as
    /// pasted content (`relay::crews_own`) or cut to a piece
    /// (`relay::typed::crew_fragment`). Another
    /// session's message is noted as [`Outcome::Peer`] and never routed.
    /// Anything about a code or an answer is also audited as
    /// `relay.noted`, without the words.
    pub fn note_prompt(&self, input: &Input) -> Result<Option<Noted>, String> {
        let now = self.host.now();
        if super::crews_own(&input.prompt)
            || super::typed::crew_fragment(&self.state, &input.prompt, now)
        {
            return Ok(None);
        }
        let base = Entry {
            at: rfc3339(now),
            unix: now,
            session_id: input.session_id.clone(),
            prompt_id: input.prompt_id.clone(),
            sha256: crate::prompts::sha256_hex(&input.prompt),
            chars: input.prompt.chars().count(),
            outcome: Outcome::NoCode,
            code: None,
            dialog: false,
            project: None,
            task: None,
            blocked_at: None,
            answer: None,
            message: None,
            reason: None,
        };
        if from_peer(&input.prompt) {
            let entry = Entry {
                outcome: Outcome::Peer,
                ..base
            };
            ledger::append(&self.state, &entry)?;
            return Ok(Some(Noted {
                entries: vec![entry],
                problem: None,
            }));
        }
        let manager = self.state.read_manager()?;
        let mut noted = Noted {
            entries: Vec::new(),
            problem: None,
        };
        if manager.is_none_or(|m| m.session_id != input.session_id) {
            noted.entries.push(Entry {
                outcome: Outcome::NotManager,
                code: super::leading_code(&input.prompt),
                ..base.clone()
            });
        } else if !route::plainly_chat(&input.prompt) {
            self.place(&base, input, &mut noted)?;
        }
        if noted.entries.is_empty() {
            noted.entries.push(base);
        }
        for entry in &noted.entries {
            ledger::append(&self.state, entry)?;
            if entry.outcome != Outcome::NoCode {
                self.audit(
                    "relay.noted",
                    entry.project.as_deref().unwrap_or(""),
                    Some(&entry.session_id),
                    "ok",
                    json!({
                        "outcome": entry.outcome,
                        "code": entry.code,
                        "task": entry.task,
                        "dialog": entry.dialog,
                        "prompt_id": entry.prompt_id,
                        "sha256": entry.sha256,
                    }),
                );
            }
        }
        Ok(Some(noted))
    }

    /// Routes `input` among the open blocks and permission prompts
    /// (`route`) and adds a line for each target, each unknown code and a
    /// problem to `noted`.
    fn place(&self, base: &Entry, input: &Input, noted: &mut Noted) -> Result<(), String> {
        let prompt = &input.prompt;
        let rows = match self.scout.list() {
            Ok(rows) => rows,
            // A prompt with no code can't answer anything without scout:
            // it is chat, as it was before plain answers.
            Err(_) if route::codes_in(prompt).is_empty() => return Ok(()),
            Err(e) => return Err(e),
        };
        let blocks = super::open_blocks(&rows);
        let dialogs = super::dialogs::read(&self.state);
        let named: Vec<route::Named> = blocks
            .iter()
            .map(|b| {
                let row = rows.iter().find(|r| r.id == b.project);
                let (question, title) =
                    row.map_or_else(Default::default, |r| crate::status::block_text(r, &b.task));
                route::Named {
                    code: b.code.clone(),
                    project: b.project.clone(),
                    task: b.task.clone(),
                    question,
                    title,
                }
            })
            .collect();
        let reply = if blocks.is_empty() {
            String::new()
        } else {
            self.host
                .last_reply(&input.session_id, &input.prompt_id)
                .unwrap_or_default()
        };
        let in_view = route::in_view(&reply, &blocks);
        let codes: Vec<String> = dialogs.iter().map(|d| d.code.clone()).collect();
        let routing = route::route(prompt, &named, &codes, &in_view);
        for (code, answer) in &routing.targets {
            noted
                .entries
                .push(target(base, prompt, code, answer, &blocks, &dialogs));
        }
        for code in &routing.unknown {
            noted.entries.push(Entry {
                outcome: Outcome::UnknownCode,
                code: Some(code.clone()),
                ..base.clone()
            });
        }
        if routing.problem.is_some() {
            noted.entries.push(Entry {
                outcome: Outcome::Unclear,
                ..base.clone()
            });
            noted.problem = routing.problem;
        }
        Ok(())
    }
}

/// Whether `prompt` is another Claude session's message, as Claude Code
/// hands it to the hook: a first line `Another Claude session sent a
/// message:`, then the body in a `<cross-session-message …>` tag (older
/// Claude Code: `<agent-message …>`). It arrives in the manager's pane
/// like a prompt, but a lead wrote it, so it never answers a block, even
/// when it names the block's code.
pub fn from_peer(prompt: &str) -> bool {
    let first = prompt.lines().find(|l| !l.trim().is_empty());
    first.is_some_and(|l| l.trim() == "Another Claude session sent a message:")
        || prompt.contains("<cross-session-message")
}

/// The ledger line for `answer` to `code` (an open block, or an open
/// permission prompt) in `prompt`.
fn target(
    base: &Entry,
    prompt: &str,
    code: &str,
    answer: &str,
    blocks: &[super::OpenBlock],
    dialogs: &[super::dialogs::OpenDialog],
) -> Entry {
    let mut entry = Entry {
        code: Some(code.to_owned()),
        ..base.clone()
    };
    let block = blocks.iter().find(|b| b.code == code);
    let dialog = dialogs.iter().find(|d| d.code == code);
    let count = blocks.iter().filter(|b| b.code == code).count()
        + dialogs.iter().filter(|d| d.code == code).count();
    entry.outcome = match (count, block, dialog) {
        (0, _, _) | (_, None, None) => Outcome::UnknownCode,
        (2.., _, _) => Outcome::Ambiguous,
        (_, Some(b), _) => {
            entry.project = Some(b.project.clone());
            entry.task = Some(b.task.clone());
            entry.blocked_at = Some(b.at.clone());
            let message = whole_message(prompt, code, answer);
            let long = |t: &str| t.chars().count() > MAX_ANSWER;
            if long(answer) || message.as_deref().is_some_and(long) {
                Outcome::TooLong
            } else {
                entry.answer = Some(answer.to_owned());
                entry.message = message;
                Outcome::Pending
            }
        }
        (_, None, Some(d)) => {
            entry.dialog = true;
            entry.project = Some(d.project.clone());
            entry.blocked_at = Some(d.first_seen.clone());
            if let Some(answer) = yes_or_no(answer) {
                entry.answer = Some(answer.to_owned());
                Outcome::Pending
            } else {
                entry.reason = Some("answer yes or no".to_owned());
                Outcome::Refused
            }
        }
    };
    entry
}

/// `prompt`, when it says more than `answer` to `code`: not for
/// `<code> <answer>` or an answer that is the whole message.
fn whole_message(prompt: &str, code: &str, answer: &str) -> Option<String> {
    let plain = answer == prompt.trim()
        || (super::leading_code(prompt).as_deref() == Some(code)
            && super::answer(prompt) == answer);
    (!plain).then(|| prompt.to_owned())
}

/// `yes` or `no` from the first word of a dialog's answer (`y`, `Yes,`
/// and `NO` count too); `None` for anything else.
fn yes_or_no(words: &str) -> Option<&'static str> {
    let first = words.split_whitespace().next()?;
    match first
        .trim_end_matches(['.', ',', '!', ':'])
        .to_ascii_lowercase()
        .as_str()
    {
        "yes" | "y" => Some("yes"),
        "no" | "n" => Some("no"),
        _ => None,
    }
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
