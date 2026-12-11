//! What the runner reads back after (and during) a round: the agent's
//! `stop.json`, the policy hook's `hook.jsonl`, `beagle sandbox stop`'s
//! request and the checkpoint. The agent can delete `stop.json` (it is in
//! its read-write `out/`), so a `"decision":"stop"` line in `hook.jsonl`
//! counts as `critical_command` on its own.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use super::folder::Layout;
use crate::stop::StopReason;

pub(crate) mod denied;

/// Largest signal file read; anything bigger is ignored with a note.
const MAX_SIGNAL: u64 = 1 << 20;

/// `out/stop.json` as the agent or the hook wrote it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AgentStop {
    pub reason: StopReason,
    pub summary: String,
}

/// Reads a small file, `None` when absent, too big or unreadable.
fn read_small(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > MAX_SIGNAL {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// The reasons the agent may set (`sandbox/docs/design.md`, "Stop
/// reasons"); anything else is ignored.
fn agent_reason(name: &str) -> Option<StopReason> {
    match name {
        "done" => Some(StopReason::Done),
        "blocked_auth" => Some(StopReason::BlockedAuth),
        "critical_command" => Some(StopReason::CriticalCommand),
        "agent_blocked" => Some(StopReason::AgentBlocked),
        _ => None,
    }
}

/// `out/stop.json`: `Ok(None)` when absent, `Err` (for the log) when it
/// is there but not one of the agent's reasons.
pub(crate) fn agent_stop(layout: &Layout) -> Result<Option<AgentStop>, String> {
    let path = layout.out().join("stop.json");
    let Some(text) = read_small(&path) else {
        return Ok(None);
    };
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("out/stop.json isn't JSON: {e}"))?;
    let name = value.get("reason").and_then(Value::as_str).unwrap_or("");
    let reason = agent_reason(name)
        .ok_or_else(|| format!("out/stop.json has reason `{name}`, which the agent can't set"))?;
    let summary = ["summary", "command"]
        .iter()
        .filter_map(|k| value.get(*k).and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join(": ");
    Ok(Some(AgentStop { reason, summary }))
}

/// Removes `out/stop.json` (a done claim whose checks failed).
pub(crate) fn clear_agent_stop(layout: &Layout) {
    let _ = fs::remove_file(layout.out().join("stop.json"));
}

/// The first `"decision":"stop"` in `out/hook.jsonl`, as `tool: input`.
pub(crate) fn hook_stop(layout: &Layout) -> Option<String> {
    let text = read_small(&layout.out().join("hook.jsonl"))?;
    text.lines().find_map(|line| {
        let v: Value = serde_json::from_str(line).ok()?;
        (v.get("decision").and_then(Value::as_str) == Some("stop")).then(|| {
            let reason = v.get("reason").and_then(Value::as_str).unwrap_or("");
            let input = v
                .get("input")
                .map(|i| match i {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            let input: String = input.chars().take(200).collect();
            format!("{reason}: {input}")
        })
    })
}

/// Moves `out/hook.jsonl` onto the end of `logs/hook.jsonl`, between
/// rounds, when the hook isn't writing.
pub(crate) fn archive_hook_log(layout: &Layout) {
    let from = layout.out().join("hook.jsonl");
    let Ok(text) = fs::read(&from) else { return };
    let appended = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(layout.logs().join("hook.jsonl"))
        .and_then(|mut f| f.write_all(&text));
    if appended.is_ok() {
        let _ = fs::remove_file(from);
    }
}

/// Whether `beagle sandbox stop` asked this run to stop.
pub(crate) fn stop_requested(layout: &Layout) -> bool {
    layout.stop_request().exists()
}

/// Copies a new or changed `out/checkpoint.md` to `checkpoint.md` and
/// `checkpoints/NNN.md`; `true` when it did. (Validation is task 14's.)
pub(crate) fn take_checkpoint(layout: &Layout, round: u32) -> bool {
    let Some(draft) = read_small(&layout.out().join("checkpoint.md")) else {
        return false;
    };
    if draft.trim().is_empty() || read_small(&layout.checkpoint()).as_deref() == Some(&draft) {
        return false;
    }
    let numbered = layout.checkpoints().join(format!("{round:03}.md"));
    beagle_utils::fs::write_atomic(layout.checkpoint(), draft.as_bytes()).is_ok()
        && beagle_utils::fs::write_atomic(numbered, draft.as_bytes()).is_ok()
}

/// The latest checkpoint, for the next prompt.
pub(crate) fn checkpoint(layout: &Layout) -> Option<String> {
    read_small(&layout.checkpoint()).filter(|c| !c.trim().is_empty())
}

/// A one-line note for `runner.log` about a stream-json line worth
/// showing in `beagle sandbox logs`: the agent's text and its tool calls.
pub(crate) fn narrate(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let content = v.get("message")?.get("content")?.as_array()?;
    let parts: Vec<String> = content
        .iter()
        .filter_map(|block| match block.get("type").and_then(Value::as_str)? {
            "text" => {
                let text = block.get("text")?.as_str()?.trim();
                let first = text.lines().next()?;
                Some(format!("agent: {}", cut(first, 160)))
            }
            "tool_use" => {
                let name = block.get("name")?.as_str()?;
                let input = block.get("input").map(Value::to_string).unwrap_or_default();
                Some(format!("tool: {name} {}", cut(&input, 160)))
            }
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" | "))
}

fn cut(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}
