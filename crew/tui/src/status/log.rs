//! Reading a scout project's `log.md`: one line per entry,
//! ``- **2026-12-11 15:31 UTC** `04-design` blocked: <reason>``.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use time::macros::format_description;
use time::PrimitiveDateTime;

use super::LogView;

/// A log line's text is cut to this many characters.
pub const LOG_TEXT_MAX: usize = 500;

/// One parsed log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// Unix seconds (minute precision).
    pub at: i64,
    /// The task id in backticks, if any.
    pub task: Option<String>,
    /// The rest of the line.
    pub text: String,
}

impl LogLine {
    /// With its age at `now`.
    pub(super) fn view(&self, now: i64) -> LogView {
        LogView {
            at: crate::state::rfc3339(self.at),
            age_secs: (now - self.at).max(0),
            task: self.task.clone(),
            text: self.text.clone(),
        }
    }
}

/// Parses one entry; `None` for anything else.
pub fn parse_line(line: &str) -> Option<LogLine> {
    let rest = line.trim_end().strip_prefix("- **")?;
    let (stamp, rest) = rest.split_once("** ")?;
    let stamp = stamp.strip_suffix(" UTC")?;
    let at = PrimitiveDateTime::parse(
        stamp,
        format_description!("[year]-[month]-[day] [hour]:[minute]"),
    )
    .ok()?
    .assume_utc()
    .unix_timestamp();
    let (task, text) = match rest.strip_prefix('`').and_then(|r| r.split_once("` ")) {
        Some((task, text)) => (Some(task.to_owned()), text),
        None => (None, rest),
    };
    // Agents and project text write these lines: one clean line each.
    Some(LogLine {
        at,
        task: task.map(|t| crate::names::clean(&t, 80)),
        text: crate::names::clean(text, LOG_TEXT_MAX),
    })
}

/// The entries in the last `max` bytes of `path` (none when unreadable).
pub(super) fn tail(path: &Path, max: u64) -> Vec<LogLine> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map_or(0, |m| m.len());
    let start = len.saturating_sub(max);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    // A cut first line is partial: drop it.
    let skip = usize::from(start > 0);
    text.lines().skip(skip).filter_map(parse_line).collect()
}

/// The newest `` `<task>` blocked: <reason> `` entry for `task`, with the
/// reason as its text.
pub(super) fn block_reason<'a>(lines: &'a [LogLine], task: &str) -> Option<&'a LogLine> {
    lines
        .iter()
        .rev()
        .find(|l| l.task.as_deref() == Some(task) && l.text.starts_with("blocked: "))
}

/// The reason part of a block entry.
pub(super) fn reason(line: &LogLine) -> &str {
    line.text.strip_prefix("blocked: ").unwrap_or(&line.text)
}
