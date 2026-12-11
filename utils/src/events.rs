//! The event spools: one JSON line per event in
//! `$XDG_STATE_HOME/beagle/events/<tool>.jsonl`, written by each tool that
//! sends phone notifications (scout, agentd, the RCA agent, Tandem's review
//! queue, and Rex through `beagle events emit`)
//! and followed by `beagle serve` (`docs/serve-push.md` at the repo root is
//! the contract).
//!
//! The record shape, the file layout and the append live here so every
//! writer agrees on them; each tool renders its own text and kinds.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub mod follow;

/// The record format's version (`v`).
pub const VERSION: u32 = 1;
/// Past this size the spool is renamed to `<tool>.jsonl.1` before the next
/// append.
pub const MAX_SPOOL_BYTES: u64 = 1 << 20;
/// `body` is cut to this many characters, so a record stays one small write.
pub const MAX_BODY_CHARS: usize = 1000;

/// One event, as one line of a spool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Format version ([`VERSION`]).
    pub v: u32,
    /// A random UUID (lowercase), unique per event.
    pub id: String,
    /// When it happened, RFC 3339 UTC.
    pub time: String,
    /// The tool (`scout`, `rex`, `agent`, `rca`, `tandem`); also the spool's
    /// file name.
    pub tool: String,
    /// The event kind, one of the tool's catalog.
    pub kind: String,
    /// The project id (scout's project; Rex's session id; agentd's
    /// project; the RCA's id; Tandem's `owner/repo#n`). Notifications
    /// thread per `<tool>-<project>`.
    pub project: String,
    /// The project title (Rex: the session name; the RCA's title).
    pub project_title: String,
    /// The task id (`NN-slug`; agentd and Tandem: the run id); `None` for
    /// project events and Rex.
    pub task: Option<String>,
    /// The task title (Rex: the tab name; agentd and Tandem: the agent);
    /// `None` when there is none.
    pub task_title: Option<String>,
    /// The banner's bold line.
    pub title: String,
    /// The banner's second line.
    pub subtitle: String,
    /// The banner's body.
    pub body: String,
    /// Where tapping it goes in the app (`beagle://<tool>/…`).
    pub link: String,
    /// Rex-only details; absent for every other tool, so older records
    /// parse unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rex: Option<Rex>,
}

/// The parts of a Rex event with no field of their own in [`Record`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rex {
    /// The output block the event is about (`block:…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    /// Which machine's Rex sent it, as a label for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// One kind of event the phone can switch on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    /// The name, as in the record's `kind`.
    pub kind: &'static str,
    /// What the app's switch says.
    pub label: &'static str,
    /// On for a newly registered phone.
    pub default: bool,
    /// Plays a sound.
    pub sound: bool,
}

/// `$XDG_STATE_HOME/beagle/events` (or `~/.local/state/beagle/events`).
#[must_use]
pub fn dir() -> Option<PathBuf> {
    crate::paths::xdg_state_home().map(|d| d.join("beagle/events"))
}

/// The spool file for `tool` in `dir`.
#[must_use]
pub fn spool(dir: &Path, tool: &str) -> PathBuf {
    dir.join(format!("{tool}.jsonl"))
}

/// The spool `spool` is renamed to when full.
#[must_use]
pub fn rotated(spool: &Path) -> PathBuf {
    spool.with_extension("jsonl.1")
}

/// Whether events are written at all (`BEAGLE_EVENTS=0` turns them off).
#[must_use]
pub fn enabled() -> bool {
    !std::env::var("BEAGLE_EVENTS").is_ok_and(|v| v == "0")
}

/// Appends `record` to its tool's spool in `dir`, rotating a full one first.
///
/// # Errors
/// The I/O error.
pub fn append(dir: &Path, record: &Record) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = spool(dir, &record.tool);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= MAX_SPOOL_BYTES) {
        std::fs::rename(&path, rotated(&path))?;
    }
    let mut line = serde_json::to_string(record).map_err(io::Error::other)?;
    line.push('\n');
    // One write of one line with O_APPEND, so writers running at once
    // never interleave.
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    file.write_all(line.as_bytes())
}

/// Writes `record` to the spool, fire and forget: off with
/// `BEAGLE_EVENTS=0`, and every failure is silent.
pub fn emit(record: &Record) {
    if !enabled() {
        return;
    }
    if let Some(dir) = dir() {
        let _ = append(&dir, record);
    }
}

/// Terminal output made fit for a notification body: escape sequences
/// and control characters removed, trailing spaces and blank runs
/// trimmed, and cut to [`MAX_BODY_CHARS`] keeping the end (the last lines
/// are the ones that matter), marked with a leading `…`.
#[must_use]
pub fn terminal_tail(raw: &str) -> String {
    let plain = strip_terminal(raw);
    let mut lines: Vec<&str> = Vec::new();
    for line in plain.lines().map(str::trim_end) {
        if line.is_empty() && lines.last().map_or(true, |l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let text = lines.join("\n");
    let count = text.chars().count();
    if count <= MAX_BODY_CHARS {
        return text;
    }
    let skip = count - (MAX_BODY_CHARS - 2);
    let tail: String = text.chars().skip(skip).collect();
    // Start on a whole line when one fits.
    let tail = match tail.find('\n') {
        Some(i) if i + 1 < tail.len() => &tail[i + 1..],
        _ => tail.as_str(),
    };
    format!("…\n{tail}")
}

/// `raw` without ANSI/VT escape sequences (CSI, OSC, DCS and the short
/// ones) or control characters other than newlines; tabs become spaces.
#[must_use]
pub fn strip_terminal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => skip_csi(&mut chars),
                Some(']' | 'P' | 'X' | '^' | '_') => skip_string(&mut chars),
                // `ESC ( B` and friends: intermediates, then one final.
                Some(' '..='/') => {
                    while chars.next_if(|c| (' '..='/').contains(c)).is_some() {}
                    chars.next();
                }
                _ => {}
            },
            '\u{9b}' => skip_csi(&mut chars),
            '\n' => out.push('\n'),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Skips a CSI sequence's parameters up to and including its final byte.
fn skip_csi(chars: &mut impl Iterator<Item = char>) {
    for c in chars {
        if ('\u{40}'..='\u{7e}').contains(&c) {
            break;
        }
    }
}

/// Skips an OSC/DCS-style string up to BEL or `ESC \`.
fn skip_string(chars: &mut std::iter::Peekable<impl Iterator<Item = char>>) {
    while let Some(c) = chars.next() {
        match c {
            '\u{7}' | '\u{9c}' => break,
            '\u{1b}' => {
                chars.next_if_eq(&'\\');
                break;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
