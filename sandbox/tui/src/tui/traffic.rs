//! The traffic tab's live feed: `logs/proxy-access.log` read a little at a
//! time and parsed with `net`'s own parser ([`Entry`]), so the rows match
//! `beagle sandbox net <id>` exactly.
//!
//! ```text
//! proxy-access.log ──▶ read from `offset` ──▶ whole lines ──▶ Entry::parse ──▶ rows
//!                      (shorter than offset: truncated, start over)
//! ```

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::net::watch::{Entry, ACCESS_LOG};

/// How many rows the tab keeps (the newest).
const KEEP: usize = 2000;

/// One access-log line as the tab shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// `net`'s row, or the raw line prefixed `?` when it didn't parse.
    pub text: String,
    /// The host `d` / `a` act on; `None` for an unparseable line.
    pub host: Option<String>,
    pub allowed: bool,
}

/// The access log being followed.
#[derive(Debug, Clone, Default)]
pub(crate) struct Feed {
    path: PathBuf,
    offset: u64,
    /// A line squid hasn't finished writing yet.
    partial: String,
    pub lines: Vec<Line>,
}

impl Feed {
    /// Follows run folder `run`'s access log from its start.
    pub(crate) fn new(run: &Path) -> Self {
        Self {
            path: run.join(ACCESS_LOG),
            ..Self::default()
        }
    }

    /// Reads what was added since the last poll; `true` when rows changed.
    pub(crate) fn poll(&mut self) -> bool {
        let Ok(mut f) = File::open(&self.path) else {
            return false;
        };
        let len = f.metadata().map_or(0, |m| m.len());
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
            self.lines.clear();
        }
        if len == self.offset || f.seek(SeekFrom::Start(self.offset)).is_err() {
            return false;
        }
        let mut buf = Vec::new();
        let Ok(n) = f.read_to_end(&mut buf) else {
            return false;
        };
        self.offset += n as u64;
        self.partial.push_str(&String::from_utf8_lossy(&buf));
        let Some(cut) = self.partial.rfind('\n') else {
            return false;
        };
        let done: String = self.partial.drain(..=cut).collect();
        let before = self.lines.len();
        self.lines
            .extend(done.lines().filter(|l| !l.trim().is_empty()).map(line_of));
        if self.lines.len() > KEEP {
            self.lines.drain(..self.lines.len() - KEEP);
        }
        self.lines.len() != before || before == KEEP
    }
}

fn line_of(raw: &str) -> Line {
    match Entry::parse(raw) {
        Some(e) => Line {
            text: e.row(),
            host: Some(e.host()).filter(|h| h != "-"),
            allowed: e.allowed(),
        },
        None => Line {
            text: format!("? {raw}"),
            host: None,
            allowed: true,
        },
    }
}
