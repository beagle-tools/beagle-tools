//! `brain/outbox/<id>.json`: writes that gave up (the remote kept moving,
//! was unreachable, or the clone's lock stayed busy). The watcher retries
//! each one after every sweep (`watch::BrainHooks`); a landed one is
//! removed. A write the scan refused or that conflicts is never kept here.

use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Change;
use crate::state::StateDir;

/// One queued write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Format version (1).
    pub v: u32,
    /// The file's name without `.json`.
    pub id: String,
    /// The `[[brains]]` name.
    pub brain: String,
    /// The lead's scout project.
    pub project: String,
    /// The lead's task (`03-add-retry`), for the commit trailer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The lead's Claude session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// When it was queued (Unix seconds).
    pub queued_at: i64,
    /// Tries so far, the first write's included.
    pub attempts: u32,
    /// Why the last try failed (no note text).
    pub last_error: String,
    /// The changes, re-applied on every try.
    pub changes: Vec<Change>,
}

/// The outbox folder.
pub fn dir(state: &StateDir) -> Result<PathBuf, String> {
    state
        .dir("brain/outbox")
        .map_err(|e| format!("state folder: {e}"))
}

/// Saves `entry` (mode 0600, replaced atomically).
pub fn save(state: &StateDir, entry: &Entry) -> Result<PathBuf, String> {
    let dir = dir(state)?;
    let path = dir.join(format!("{}.json", entry.id));
    let tmp = dir.join(format!(".{}.tmp", entry.id));
    let text = serde_json::to_string_pretty(entry).map_err(|e| format!("outbox: {e}"))?;
    {
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("outbox: {e}"))?;
        f.write_all(text.as_bytes())
            .map_err(|e| format!("outbox: {e}"))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("outbox: {e}"))?;
    Ok(path)
}

/// Every queued write, oldest first. Unreadable files are reported, not
/// dropped.
pub fn list(state: &StateDir) -> (Vec<Entry>, Vec<String>) {
    let Ok(dir) = dir(state) else {
        return (Vec::new(), Vec::new());
    };
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    let Ok(read) = std::fs::read_dir(&dir) else {
        return (entries, problems);
    };
    for item in read.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Entry>(&t).map_err(|e| e.to_string()))
        {
            Ok(e) => entries.push(e),
            Err(e) => problems.push(format!("brain outbox {}: {e}", path.display())),
        }
    }
    entries.sort_by(|a, b| (a.queued_at, &a.id).cmp(&(b.queued_at, &b.id)));
    (entries, problems)
}

/// Removes a queued write.
pub fn remove(state: &StateDir, id: &str) {
    if let Ok(dir) = dir(state) {
        let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
    }
}
