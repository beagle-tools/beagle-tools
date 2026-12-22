//! Classify runner output lines into [`RunEventKind`]s, and parse the
//! `tandem_comment` contract agents use to emit review comments.
//!
//! Same approach as agentd's monitor: a line that parses as JSON with a
//! `"type"` field is a structured runner event; everything else is raw.

use serde::Deserialize;
use tandem_core::agent::RunEventKind;

/// The payload an agent emits for one review comment.
///
/// Contract (documented to the agent in its run context):
/// `{"type":"tandem_comment","path":"src/x.rs","side":"new","line":42,
///   "severity":"issue","body":"..."}`
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AgentComment {
    /// Repo-relative file path; empty for a PR-level comment.
    pub path: String,
    /// `"old"` or `"new"`; defaults to `"new"` when omitted.
    #[serde(default = "default_side")]
    pub side: String,
    /// 1-based anchor line on `side`; 0 for a PR-level comment.
    pub line: u64,
    /// `info` / `suggestion` / `issue` / `blocker`; defaults to `suggestion` when
    /// omitted. Unknown values are mapped by the caller.
    #[serde(default = "default_severity")]
    pub severity: String,
    /// What kind of remark this is, e.g. "coding-standards".
    #[serde(default)]
    pub tag: Option<String>,
    /// Markdown body.
    pub body: String,
    /// Set when the comment is a reply within an existing thread.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Inclusive end line for a multi-line anchor.
    #[serde(default)]
    pub end_line: Option<u64>,
    /// Exact replacement code for the anchored lines (a committable
    /// suggested change, GitHub-style).
    #[serde(default)]
    pub suggestion: Option<String>,
}

fn default_side() -> String {
    "new".to_owned()
}

fn default_severity() -> String {
    "suggestion".to_owned()
}

#[derive(Debug, Deserialize)]
struct TypedLine {
    #[serde(rename = "type")]
    kind: String,
}

/// Classify one line of runner stdout.
pub fn classify_line(line: &str) -> RunEventKind {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return RunEventKind::Raw;
    }
    match serde_json::from_str::<TypedLine>(trimmed) {
        Ok(t) if t.kind == "tandem_comment" => RunEventKind::Comment,
        Ok(t) if t.kind == "tandem_summary" => RunEventKind::Summary,
        Ok(_) => RunEventKind::Runner,
        Err(_) => RunEventKind::Raw,
    }
}

/// The payload an agent emits for the PR-level summary:
/// `{"type":"tandem_summary","body":"<markdown>"}`
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AgentSummary {
    /// Markdown body of the summary.
    pub body: String,
}

/// Parse a `tandem_summary` line. `None` when the line isn't one.
pub fn parse_summary(line: &str) -> Option<AgentSummary> {
    let trimmed = line.trim();
    if classify_line(trimmed) != RunEventKind::Summary {
        return None;
    }
    let parsed: AgentSummary = serde_json::from_str(trimmed).ok()?;
    (!parsed.body.trim().is_empty()).then_some(parsed)
}

/// Parse an `tandem_comment` line. Returns `None` when the line is not a
/// valid comment payload.
pub fn parse_comment(line: &str) -> Option<AgentComment> {
    let trimmed = line.trim();
    if classify_line(trimmed) != RunEventKind::Comment {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

impl AgentComment {
    /// Canonical re-serialization (always includes the `type` tag).
    pub fn to_payload(&self) -> String {
        serde_json::json!({
            "type": "tandem_comment",
            "path": self.path,
            "side": self.side,
            "line": self.line,
            "severity": self.severity,
            "tag": self.tag,
            "body": self.body,
            "parent_id": self.parent_id,
            "end_line": self.end_line,
            "suggestion": self.suggestion,
        })
        .to_string()
    }

    /// Key for de-duplicating the same comment arriving via multiple
    /// channels (stdout line, embedded assistant text, comments file).
    pub fn dedupe_key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.path,
            self.side,
            self.line,
            self.body,
            self.parent_id.as_deref().unwrap_or("")
        )
    }
}

/// Pull `tandem_comment` lines out of a structured runner envelope.
///
/// Headless claude wraps everything in stream-json envelopes, so when
/// the model "prints" a comment it actually lands inside an assistant
/// text block or the final `result` text — this digs them out.
pub fn extract_embedded_comments(payload: &str) -> Vec<AgentComment> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return Vec::new();
    };
    envelope_texts(&value)
        .into_iter()
        .flat_map(str::lines)
        .filter_map(parse_comment)
        .collect()
}

/// Same dig as [`extract_embedded_comments`], for the single
/// `tandem_summary` line. Takes the last one if the agent emitted more
/// than one — that's its latest word on the PR.
pub fn extract_embedded_summary(payload: &str) -> Option<AgentSummary> {
    let value = serde_json::from_str::<serde_json::Value>(payload).ok()?;
    envelope_texts(&value)
        .into_iter()
        .flat_map(str::lines)
        .filter_map(parse_summary)
        .next_back()
}

/// The model text inside a runner envelope: claude's assistant text
/// blocks or final `result`, or a Grok Build streaming-json
/// `{"type":"text","text":"..."}` event. Empty for anything else.
fn envelope_texts(value: &serde_json::Value) -> Vec<&str> {
    match str_at(value, "type") {
        Some("assistant") => value
            .pointer("/message/content")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter(|item| str_at(item, "type") == Some("text"))
            .filter_map(|item| str_at(item, "text"))
            .collect(),
        Some("result") => str_at(value, "result").into_iter().collect(),
        Some("text") => str_at(value, "text").into_iter().collect(),
        _ => Vec::new(),
    }
}

/// `value[key]` when it is a string.
fn str_at<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(|t| t.as_str())
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
