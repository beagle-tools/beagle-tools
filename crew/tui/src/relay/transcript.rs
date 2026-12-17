//! The prompt the user typed, as Claude Code saved it: the transcript
//! line `{"type":"user","promptId":<id>,"message":{"content":"<text>"}}`.
//! Claude Code writes it right after the prompt hook, so a prompt the hook
//! was handed by anything else (a `Bash` call running the hook) has none.
//! Tool results are `user` lines too, but their content is a list of
//! `tool_result` blocks and they carry no `promptId` of their own prompt.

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
    text.lines()
        .rev()
        .filter(|l| l.contains(prompt_id))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| {
            v.get("type").and_then(Value::as_str) == Some("user")
                && v.get("promptId").and_then(Value::as_str) == Some(prompt_id)
                && v.get("isMeta").and_then(Value::as_bool) != Some(true)
        })
        .and_then(|v| content_text(v.get("message")?.get("content")?))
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
    user_turn_in(&String::from_utf8_lossy(&bytes), prompt_id)
}
