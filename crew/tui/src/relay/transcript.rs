//! The prompt the user typed, as Claude Code saved it: the transcript
//! line `{"type":"user","promptId":<id>,"message":{"content":"<text>"}}`.
//! Claude Code writes it right after the prompt hook, so a prompt the hook
//! was handed by anything else (a `Bash` call running the hook) has none.
//! Tool results are `user` lines too, and carry the same `promptId` as
//! the prompt they follow; their content is a list of `tool_result`
//! blocks, so they never count.
//!
//! Not every prompt is the user's typing: another Claude session's
//! message, a background task's notification and a scheduled loop arrive
//! as prompts too, and crew types its own `[crew …]` lines into the pane
//! like a person ([`Turn::NotTyped`]).
//!
//! The manager's last reply (what the user saw when they typed a prompt)
//! is the text of the `assistant` lines after the last prompt the user
//! typed: their `text` blocks only, never a tool call or result.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

/// How much of a transcript's end is read.
const TAIL: u64 = 4 << 20;

/// A prompt's line in a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Turn {
    /// The user typed it: its text.
    Typed(String),
    /// A prompt the user did not type: another session's message, a
    /// notification, or crew's own `[crew …]` line.
    NotTyped,
}

/// The `user` line for `prompt_id` in transcript `text`: a string content,
/// or text blocks only (never a tool result). A line the user typed wins
/// over one they did not (Claude Code gives meta lines the prompt's id
/// too), and one marked as typed wins over an unmarked one (an
/// `[Request interrupted by user]` line); else the first.
pub fn user_turn_in(text: &str, prompt_id: &str) -> Option<Turn> {
    if prompt_id.is_empty() {
        return None;
    }
    // Every line of the turn carries the prompt's `promptId`, tool results
    // included (Claude Code 2.1.30x): take the line that is the typed
    // prompt itself, never one with a tool's result.
    let mut best: Option<(u8, Turn)> = None;
    for v in text
        .lines()
        .filter(|l| l.contains(prompt_id))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("promptId").and_then(Value::as_str) == Some(prompt_id))
    {
        let Some((rank, turn)) = prompt(&v) else {
            continue;
        };
        if best.as_ref().is_none_or(|(b, _)| rank > *b) {
            best = Some((rank, turn));
        }
    }
    best.map(|(_, turn)| turn)
}

/// `v` as a prompt (a `user` line with text content that is not a tool
/// result) and its rank: 2 marked as the user's, 1 unmarked, 0 not typed.
///
/// Not typed: `isMeta`, an `origin.kind` other than `human` (`peer` for
/// another session's message), a `promptSource` other than `typed` or
/// `queued` (typed while the manager was busy), or crew's own `[crew …]`
/// line, pasted-content wrapper or not (`relay::crews_own`). Older Claude Code writes none of these fields, so an unmarked
/// line still counts.
fn prompt(v: &Value) -> Option<(u8, Turn)> {
    let user =
        v.get("type").and_then(Value::as_str) == Some("user") && v.get("toolUseResult").is_none();
    if !user {
        return None;
    }
    let text = content_text(v.get("message")?.get("content")?)?;
    let field = |k: &str| v.get(k).and_then(Value::as_str);
    let kind = v.get("origin").and_then(|o| o.get("kind")?.as_str());
    let not_typed = v.get("isMeta").and_then(Value::as_bool) == Some(true)
        || kind.is_some_and(|k| k != "human")
        || field("promptSource").is_some_and(|s| !matches!(s, "typed" | "queued"))
        || super::crews_own(&text);
    Some(if not_typed {
        (0, Turn::NotTyped)
    } else if kind.is_some() || field("promptSource").is_some() {
        (2, Turn::Typed(text))
    } else {
        (1, Turn::Typed(text))
    })
}

/// The text of `v` when it is a prompt the user typed ([`prompt`]).
fn typed(v: &Value) -> Option<String> {
    match prompt(v)? {
        (_, Turn::Typed(text)) => Some(text),
        (_, Turn::NotTyped) => None,
    }
}

/// The manager's words in transcript `text` since the last prompt the
/// user typed before `prompt_id` (crew's own `[crew …]` lines, other
/// sessions' messages and notifications are not the user's, so the
/// replies to them count too): the `text` content of the `assistant`
/// lines, never tool calls. Lines from `prompt_id` on are not read.
pub fn last_reply_in(text: &str, prompt_id: &str) -> String {
    let mut reply = String::new();
    for v in text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        match v.get("type").and_then(Value::as_str) {
            Some("user") => {
                if typed(&v).is_none() {
                    continue;
                }
                let id = v.get("promptId").and_then(Value::as_str);
                if !prompt_id.is_empty() && id == Some(prompt_id) {
                    break;
                }
                reply.clear();
            }
            Some("assistant") => {
                let content = v.get("message").and_then(|m| m.get("content"));
                for t in assistant_text(content) {
                    reply.push_str(t);
                    reply.push('\n');
                }
            }
            _ => {}
        }
    }
    reply
}

/// The text of an assistant line's content: a string, or its `text`
/// blocks.
fn assistant_text(content: Option<&Value>) -> Vec<&str> {
    match content {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text")?.as_str())
            .collect(),
        _ => Vec::new(),
    }
}

fn content_text(content: &Value) -> Option<String> {
    if let Some(s) = content.as_str() {
        return Some(s.to_owned());
    }
    let blocks = content.as_array()?;
    let mut text = String::new();
    for b in blocks {
        if b.get("type").and_then(Value::as_str) != Some("text") {
            return None;
        }
        text.push_str(b.get("text")?.as_str()?);
    }
    Some(text)
}

/// [`user_turn_in`] on `session_id`'s transcript under `claude_dir`
/// (`projects/*/<id>.jsonl`), reading its last few MiB.
pub fn user_turn(claude_dir: &Path, session_id: &str, prompt_id: &str) -> Option<Turn> {
    user_turn_in(&tail(claude_dir, session_id)?, prompt_id)
}

/// [`last_reply_in`] on `session_id`'s transcript under `claude_dir`.
pub fn last_reply(claude_dir: &Path, session_id: &str, prompt_id: &str) -> Option<String> {
    Some(last_reply_in(&tail(claude_dir, session_id)?, prompt_id))
}

/// The last few MiB of `session_id`'s transcript under `claude_dir`.
fn tail(claude_dir: &Path, session_id: &str) -> Option<String> {
    let name = format!("{session_id}.jsonl");
    let file = std::fs::read_dir(claude_dir.join("projects"))
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path().join(&name))
        .find(|p| p.is_file())?;
    let mut f = std::fs::File::open(file).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    f.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
