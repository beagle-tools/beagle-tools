//! The prompt the user typed, as Claude Code saved it: the transcript
//! line `{"type":"user","promptId":<id>,"message":{"content":"<text>"}}`.
//! Claude Code writes it right after the prompt hook, so a prompt the hook
//! was handed by anything else (a `Bash` call running the hook) has none.
//! Tool results are `user` lines too, and carry the same `promptId` as
//! the prompt they follow; their content is a list of `tool_result`
//! blocks, so they never count.
//!
//! The manager's last reply (what the user saw when they typed a prompt)
//! is the text of the `assistant` lines after the last prompt the user
//! typed: their `text` blocks only, never a tool call or result.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

/// How much of a transcript's end is read.
const TAIL: u64 = 4 << 20;

/// The text of the `user` line for `prompt_id` in transcript `text`: a
/// string content, or text blocks only (never a tool result). The last
/// such line wins.
pub fn user_turn_in(text: &str, prompt_id: &str) -> Option<String> {
    if prompt_id.is_empty() {
        return None;
    }
    // Every line of the turn carries the prompt's `promptId`, tool results
    // included (Claude Code 2.1.30x): take the line that is the typed
    // prompt itself, never one with a tool's result.
    text.lines()
        .filter(|l| l.contains(prompt_id))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("promptId").and_then(Value::as_str) == Some(prompt_id))
        .find_map(|v| typed(&v))
}

/// The text of `v` when it is a prompt typed into the session (a `user`
/// line that is not meta and not a tool result).
fn typed(v: &Value) -> Option<String> {
    let user = v.get("type").and_then(Value::as_str) == Some("user")
        && v.get("isMeta").and_then(Value::as_bool) != Some(true)
        && v.get("toolUseResult").is_none();
    user.then(|| content_text(v.get("message")?.get("content")?))
        .flatten()
}

/// The manager's words in transcript `text` since the last prompt the
/// user typed before `prompt_id` (crew's own `[crew …]` lines are not the
/// user's, so the replies to them count too): the `text` content of the
/// `assistant` lines, never tool calls. Lines from `prompt_id` on are not
/// read.
pub fn last_reply_in(text: &str, prompt_id: &str) -> String {
    let mut reply = String::new();
    for v in text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        match v.get("type").and_then(Value::as_str) {
            Some("user") => {
                let Some(prompt) = typed(&v) else { continue };
                let id = v.get("promptId").and_then(Value::as_str);
                if !prompt_id.is_empty() && id == Some(prompt_id) {
                    break;
                }
                if !prompt.trim_start().starts_with("[crew") {
                    reply.clear();
                }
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
pub fn user_turn(claude_dir: &Path, session_id: &str, prompt_id: &str) -> Option<String> {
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
