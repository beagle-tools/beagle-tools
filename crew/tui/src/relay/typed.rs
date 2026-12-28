//! `<state>/relay/typed.jsonl`: the lines crew typed into the manager's
//! pane in the last [`WINDOW`] seconds, so the hook knows a piece of one.
//!
//! A line typed just as a turn starts can reach the manager cut: Claude
//! Code queued only its tail as a prompt (seen live: "ction…: Can you
//! create…", with no `[crew` prefix left), and the hook read crew's text as
//! the user's. A prompt that is a piece of a recent crew line is crew's
//! own ([`crew_fragment`]), never an answer.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;

use serde::{Deserialize, Serialize};

use crate::state::StateDir;

/// How long a typed line is kept, in seconds.
pub const WINDOW: i64 = 30 * 60;

/// The shortest piece that counts as a fragment, in characters: shorter
/// text ("yes", "k3f7 yes") may well be the user's and appear in crew's
/// lines by chance.
pub const MIN_FRAGMENT: usize = 24;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Line {
    unix: i64,
    text: String,
}

/// Notes `text` as typed into the manager's pane at `now`, dropping lines
/// older than [`WINDOW`] (mode 0600, under the `relay` lock).
pub fn record(state: &StateDir, text: &str, now: i64) -> Result<(), String> {
    let _lock = state
        .lock("relay")
        .map_err(|e| format!("relay lock: {e}"))?;
    let dir = state
        .dir("relay")
        .map_err(|e| format!("relay folder: {e}"))?;
    let mut lines = recent(state, now);
    lines.push(Line {
        unix: now,
        text: text.to_owned(),
    });
    let mut body = String::new();
    for l in &lines {
        body.push_str(&serde_json::to_string(l).map_err(|e| e.to_string())?);
        body.push('\n');
    }
    let path = dir.join("typed.jsonl");
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut f| f.write_all(body.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn recent(state: &StateDir, now: i64) -> Vec<Line> {
    std::fs::read_to_string(state.root().join("relay").join("typed.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Line>(l).ok())
        .filter(|l| now - l.unix <= WINDOW)
        .collect()
}

/// Whether `prompt` is a piece of a line crew typed into the manager in
/// the last [`WINDOW`] seconds: pasted-content tags stripped and spaces
/// collapsed, at least [`MIN_FRAGMENT`] characters, found inside one.
pub fn crew_fragment(state: &StateDir, prompt: &str, now: i64) -> bool {
    let piece = squash(&untag(prompt));
    if piece.chars().count() < MIN_FRAGMENT {
        return false;
    }
    recent(state, now)
        .iter()
        .any(|l| squash(&l.text).contains(&piece))
}

/// `text` without Claude Code's `<pasted_content …>` and
/// `</pasted_content>` tags.
fn untag(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = [rest.find("<pasted_content"), rest.find("</pasted_content")]
        .into_iter()
        .flatten()
        .min()
    {
        out.push_str(&rest[..i]);
        match rest[i..].find('>') {
            Some(end) => rest = &rest[i + end + 1..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
