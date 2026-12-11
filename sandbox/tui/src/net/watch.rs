//! `beagle sandbox net <id> [--follow|--no-follow] [--json]`: the run's
//! proxy access log (`logs/proxy-access.log`, one JSON object per line,
//! written by squid) as readable rows, or as JSON lines with an `allowed`
//! field added.
//!
//! ```text
//! logs/proxy-access.log ──▶ read from the start ──▶ parse each line ──▶ row / JSON
//!                             └─ --follow: poll for new lines, reopen when truncated
//! ```
//!
//! `port` and `status` are strings in the log (squid writes `-` for a
//! request it couldn't parse), and `result` is squid's code: `TCP_DENIED`
//! is a refusal, anything else got through the proxy.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde_json::{Map, Value};

/// The access log, relative to the run folder.
pub(crate) const ACCESS_LOG: &str = "logs/proxy-access.log";

/// One access-log line, read leniently: a missing or odd field shows as
/// `-` (or 0) instead of dropping the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The fields as logged.
    pub fields: Map<String, Value>,
}

impl Entry {
    /// Parses one line; `None` when it isn't a JSON object.
    pub(crate) fn parse(line: &str) -> Option<Self> {
        match serde_json::from_str(line.trim()) {
            Ok(Value::Object(fields)) => Some(Self { fields }),
            _ => None,
        }
    }

    /// A text field, `-` when missing or empty.
    pub(crate) fn text(&self, key: &str) -> String {
        match self.fields.get(key) {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => "-".to_owned(),
        }
    }

    /// A byte count, 0 when missing or negative.
    pub(crate) fn bytes(&self, key: &str) -> u64 {
        self.fields.get(key).and_then(Value::as_u64).unwrap_or(0)
    }

    /// The host asked for, `-` when the line has none (the TUI's `d` / `a`).
    pub(crate) fn host(&self) -> String {
        self.text("host")
    }

    /// Whether the proxy let it through: squid's result isn't a `DENIED` one.
    pub(crate) fn allowed(&self) -> bool {
        !self.text("result").contains("DENIED")
    }

    /// `host`, plus `:port` unless it is 443.
    fn target(&self) -> String {
        let (host, port) = (self.text("host"), self.text("port"));
        if port == "443" || port == "-" {
            host
        } else {
            format!("{host}:{port}")
        }
    }

    /// The readable row, lined up under [`header`].
    pub(crate) fn row(&self) -> String {
        columns([
            &self.text("time"),
            &self.text("method"),
            &self.target(),
            &self.text("status"),
            &human(self.bytes("req_bytes")),
            &human(self.bytes("reply_bytes")),
            if self.allowed() { "allowed" } else { "DENIED" },
        ])
    }

    /// The line as JSON, with `allowed` added.
    pub(crate) fn json(&self) -> String {
        let mut fields = self.fields.clone();
        fields.insert("allowed".to_owned(), Value::Bool(self.allowed()));
        Value::Object(fields).to_string()
    }
}

/// time, method, host, status, sent, received, verdict, lined up.
fn columns(c: [&str; 7]) -> String {
    format!(
        "{:<20}  {:<7}  {:<34}  {:>6}  {:>9}  {:>9}  {}",
        c[0], c[1], c[2], c[3], c[4], c[5], c[6]
    )
}

/// The column names for [`Entry::row`].
pub(crate) fn header() -> String {
    columns([
        "TIME (UTC)",
        "METHOD",
        "HOST",
        "STATUS",
        "SENT",
        "RECEIVED",
        "VERDICT",
    ])
}

/// Bytes as `512 B`, `1.5 KiB`, `2.0 MiB`.
pub(crate) fn human(n: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if n < 1024 {
        return format!("{n} B");
    }
    #[allow(clippy::cast_precision_loss)] // a display value
    let mut v = n as f64 / 1024.0;
    let mut unit = 0;
    while v >= 1024.0 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

/// How to print the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Options {
    /// Keep watching for new lines.
    pub follow: bool,
    /// JSON lines instead of rows.
    pub json: bool,
}

/// Prints one line of the log; `false` once `out` is gone (a closed pipe).
fn emit(line: &str, opts: Options, out: &mut dyn Write) -> bool {
    if line.trim().is_empty() {
        return true;
    }
    let text = match (Entry::parse(line), opts.json) {
        (Some(e), true) => e.json(),
        (Some(e), false) => e.row(),
        // Not JSON: pass it through rather than hide it.
        (None, true) => Value::Object(Map::from_iter([(
            "unparsed".to_owned(),
            Value::String(line.to_owned()),
        )]))
        .to_string(),
        (None, false) => format!("? {line}"),
    };
    writeln!(out, "{text}").and_then(|()| out.flush()).is_ok()
}

/// Prints the log at `path`. Without `follow` it prints what is there and
/// returns (`NotFound` if there is no log yet). With it, it waits for the
/// log, then calls `wait` between polls until `wait` returns `false` or
/// `out` closes. A line still being written is held until its newline.
pub(crate) fn tail(
    path: &Path,
    opts: Options,
    out: &mut dyn Write,
    wait: &mut dyn FnMut() -> bool,
) -> io::Result<()> {
    if !opts.json && writeln!(out, "{}", header()).is_err() {
        return Ok(());
    }
    let mut file = loop {
        match File::open(path) {
            Ok(f) => break f,
            Err(e) if e.kind() == io::ErrorKind::NotFound && opts.follow => {
                if !wait() {
                    return Ok(());
                }
            }
            Err(e) => return Err(e),
        }
    };
    let (mut pos, mut pending) = (0_u64, String::new());
    loop {
        // Truncated (or replaced by a shorter file): start over.
        if file.metadata()?.len() < pos {
            file = File::open(path)?;
            pos = 0;
            pending.clear();
        }
        file.seek(SeekFrom::Start(pos))?;
        let mut chunk = Vec::new();
        file.read_to_end(&mut chunk)?;
        pos += chunk.len() as u64;
        pending.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(end) = pending.find('\n') {
            let line: String = pending.drain(..=end).collect();
            if !emit(line.trim_end_matches(['\n', '\r']), opts, out) {
                return Ok(());
            }
        }
        if !opts.follow || !wait() {
            return Ok(());
        }
    }
}
