//! `<state>/relay/ledger.jsonl`: one line per prompt the manager's hook
//! saw, or one per block or permission prompt it answers (same prompt id
//! and hash, each its own code). Only an answer keeps its words (the relay
//! needs them); every other prompt is kept as its hash and length.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::state::StateDir;

/// What the hook made of a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No answer: the user talking to the manager.
    NoCode,
    /// It answers an open block or permission prompt: waiting to be
    /// relayed.
    Pending,
    /// It names a code no open block or prompt has (stale or mistyped).
    UnknownCode,
    /// It reads like an answer crew could not route (a part ambiguous,
    /// unmatched or conflicting): nothing relayed.
    Unclear,
    /// A code two open blocks share: nothing is relayed.
    Ambiguous,
    /// An answer longer than [`MAX_ANSWER`] characters.
    TooLong,
    /// The hook ran for a session that is not the manager's.
    NotManager,
    /// Another Claude session's message, not the user's typing
    /// (`hook::from_peer`): never routed.
    Peer,
    /// The watcher typed the answer into the lead's pane.
    Sent,
    /// The watcher gave up on a pending answer (`reason` says why).
    Refused,
    /// The watcher told the manager a pending answer waits for its busy
    /// lead. The answer stays pending: this line closes nothing, it only
    /// keeps the manager from being told twice (across watcher restarts).
    Queued,
}

/// The longest answer crew relays, in characters.
pub const MAX_ANSWER: usize = 1500;

/// One ledger line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// When the hook (or the watcher) wrote the line (RFC 3339).
    pub at: String,
    /// The same, in Unix seconds.
    #[serde(default)]
    pub unix: i64,
    /// The Claude session the prompt was typed in.
    pub session_id: String,
    /// Claude Code's id for the prompt (its transcript line's `promptId`).
    pub prompt_id: String,
    /// The lowercase hex SHA-256 of the whole prompt.
    pub sha256: String,
    /// Its length in characters.
    pub chars: usize,
    /// What the hook made of it.
    pub outcome: Outcome,
    /// The code of the block or prompt it answers (or the unknown code).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The code names a lead's permission prompt (`relay::dialogs`), not
    /// a block: `task` is `None`, `blocked_at` is when the prompt was first
    /// seen, and `answer` is `yes` or `no`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dialog: bool,
    /// The block's project, for a live code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The block's task, for a live code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The block's time (scout's `changed`), for a live code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_at: Option<String>,
    /// The answer to this block (`route`), for [`Outcome::Pending`] and
    /// [`Outcome::Sent`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// The user's whole message, when it is more than `answer` (it
    /// answered several blocks, or the code stood inside it); kept only
    /// with `answer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Why it was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The ledger's path in `state`.
pub fn path(state: &StateDir) -> PathBuf {
    state.root().join("relay").join("ledger.jsonl")
}

/// Appends `entry` under the `relay` lock (mode 0600).
pub fn append(state: &StateDir, entry: &Entry) -> Result<(), String> {
    let _lock = state
        .lock("relay")
        .map_err(|e| format!("relay lock: {e}"))?;
    let dir = state
        .dir("relay")
        .map_err(|e| format!("relay folder: {e}"))?;
    let mut line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    line.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join("ledger.jsonl"))
        .and_then(|mut f| f.write_all(line.as_bytes()))
        .map_err(|e| format!("{}: {e}", path(state).display()))
}

/// Every readable line of the ledger, oldest first (none when missing).
pub fn read(state: &StateDir) -> Vec<Entry> {
    std::fs::read_to_string(path(state))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// The pending lines in `entries` that no closing line (sent or refused,
/// for the same prompt and code) answers yet: one prompt may answer
/// several blocks, so a line is closed only by its own prompt and code.
pub fn open_pending(entries: &[Entry]) -> Vec<&Entry> {
    entries
        .iter()
        .filter(|e| e.outcome == Outcome::Pending)
        .filter(|e| {
            !entries.iter().any(|d| {
                matches!(d.outcome, Outcome::Sent | Outcome::Refused)
                    && d.prompt_id == e.prompt_id
                    && d.code == e.code
            })
        })
        .collect()
}

/// Whether a user's answer to `project`'s lead waits to be relayed (or
/// pressed): crew types nothing else into that lead meanwhile, since a
/// lead made busy could leave the answer to be refused.
pub fn pending_for(state: &StateDir, project: &str) -> bool {
    open_pending(&read(state))
        .iter()
        .any(|e| e.project.as_deref() == Some(project))
}
