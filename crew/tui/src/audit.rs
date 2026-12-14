//! `audit.jsonl`: one JSON line for every state-changing crew action
//! (`crew/docs/design.md`, "State on disk"). Append-only, in the state
//! folder, rotated at 10 MB with 5 old files kept.
//!
//! ```text
//! Crew::audit(action, project, session, result, detail)
//!   ──▶ Line { v, time, action, result, actor{kind, project?, session?}, project,
//!              session?, config?, detail }
//!   ──▶ locks/audit.lock ▶ rotate? ▶ O_APPEND write of one line ▶ unlock
//! beagle crew audit [--since DUR] [--project P] [--json] ──▶ read ▶ filter ▶ print
//! ```
//!
//! Writers hold `locks/audit.lock` while they append and rotate, so lines
//! never interleave and a rotation never loses one. Never logged: message
//! bodies, prompt text, note text, secret values; a nudge logs its kind.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::lead::Actor;
use crate::state::{rfc3339, StateDir};

/// The log's file name in the state folder.
pub const FILE: &str = "audit.jsonl";

/// Rotate when the file reaches this size.
const ROTATE_AT: u64 = 10 * 1024 * 1024;

/// Rotated files kept (`audit.jsonl.1` … `.5`).
const KEEP: u32 = 5;

/// Who asked for an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorView {
    /// `user`, `manager`, `lead`, `watcher`, `sweep`.
    pub kind: String,
    /// A lead's project (`BEAGLE_CREW_PROJECT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The asking Claude session (`CLAUDE_CODE_SESSION_ID`), for the
    /// manager and leads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl ActorView {
    /// `actor` plus what its environment says about it. Attribution, not
    /// authentication: any local process could set these.
    pub fn of(actor: Actor) -> Self {
        let env = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| crate::names::clean(&v, 80))
                .filter(|v| !v.is_empty())
        };
        let (project, session) = match actor {
            Actor::Lead => (env("BEAGLE_CREW_PROJECT"), env("CLAUDE_CODE_SESSION_ID")),
            Actor::Manager => (None, env("CLAUDE_CODE_SESSION_ID")),
            _ => (None, None),
        };
        Self {
            kind: actor.as_str().to_owned(),
            project,
            session,
        }
    }

    /// `user`, `manager`, `lead:<project>`, `watcher`, `sweep`.
    pub fn label(&self) -> String {
        match &self.project {
            Some(p) => format!("{}:{p}", self.kind),
            None => self.kind.clone(),
        }
    }
}

/// One line of `audit.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Format version (1).
    pub v: u32,
    /// RFC 3339 UTC.
    pub time: String,
    /// `lead.start`, `lead.stop`, `killswitch.on`, `limit.refused`, …
    pub action: String,
    /// `ok`, `refused` or `error`.
    pub result: String,
    /// Who asked.
    pub actor: ActorView,
    /// The scout project it is about (empty for the manager and crew-wide
    /// actions).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    /// The Claude session acted on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The crew.toml the command ran with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    /// Action-specific fields (never message or prompt text).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub detail: Value,
}

impl Line {
    /// A line stamped `now` (Unix seconds).
    pub fn new(now: i64, action: &str, result: &str, actor: ActorView) -> Self {
        Self {
            v: 1,
            time: rfc3339(now),
            action: action.to_owned(),
            result: result.to_owned(),
            actor,
            project: String::new(),
            session: None,
            config: None,
            detail: Value::Null,
        }
    }

    /// Its time as Unix seconds, when it parses.
    pub fn unix(&self) -> Option<i64> {
        time::OffsetDateTime::parse(&self.time, &time::format_description::well_known::Rfc3339)
            .ok()
            .map(time::OffsetDateTime::unix_timestamp)
    }
}

/// `<state>/audit.jsonl`.
pub fn path(state: &StateDir) -> PathBuf {
    state.root().join(FILE)
}

/// Appends `line`: one `write` of the whole line on an `O_APPEND` file
/// (mode 0600), under `locks/audit.lock`, rotating first when the file is
/// full.
pub fn append(state: &StateDir, line: &Line) -> Result<(), String> {
    let mut text = serde_json::to_string(line).map_err(|e| e.to_string())?;
    text.push('\n');
    state.dir("").map_err(|e| format!("state folder: {e}"))?;
    let _lock = state
        .lock("audit")
        .map_err(|e| format!("lock audit: {e}"))?;
    let file = path(state);
    if std::fs::metadata(&file).is_ok_and(|m| m.len() >= ROTATE_AT) {
        rotate(&file);
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    f.write_all(text.as_bytes())
        .and_then(|()| f.flush())
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// `audit.jsonl` → `.1`, `.1` → `.2`, …; the oldest past [`KEEP`] goes.
fn rotate(file: &std::path::Path) {
    let numbered = |n: u32| PathBuf::from(format!("{}.{n}", file.display()));
    let _ = std::fs::remove_file(numbered(KEEP));
    for n in (1..KEEP).rev() {
        let _ = std::fs::rename(numbered(n), numbered(n + 1));
    }
    let _ = std::fs::rename(file, numbered(1));
}

/// Every line, oldest first (rotated files included); lines that don't
/// parse are skipped.
pub fn read(state: &StateDir) -> Vec<Line> {
    let file = path(state);
    let mut files: Vec<PathBuf> = (1..=KEEP)
        .rev()
        .map(|n| PathBuf::from(format!("{}.{n}", file.display())))
        .collect();
    files.push(file);
    files
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .flat_map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str::<Line>(l).ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The lines in the last `max` bytes of the current file, newest first
/// (rotated files are not read): for a view refreshed every few seconds.
pub fn tail(state: &StateDir, max: u64) -> Vec<Line> {
    let mut lines: Vec<Line> = crate::status::log::tail_text(&path(state), max)
        .lines()
        .filter_map(|l| serde_json::from_str::<Line>(l).ok())
        .collect();
    lines.reverse();
    lines
}

/// What `beagle crew audit` shows.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Only lines at or after this Unix time.
    pub since: Option<i64>,
    /// Only lines about this project.
    pub project: Option<String>,
}

/// The lines `filter` keeps, oldest first.
pub fn query(state: &StateDir, filter: &Filter) -> Vec<Line> {
    read(state)
        .into_iter()
        .filter(|l| {
            filter
                .since
                .is_none_or(|s| l.unix().is_some_and(|t| t >= s))
        })
        .filter(|l| filter.project.as_deref().is_none_or(|p| l.project == p))
        .collect()
}

/// One line per entry: time, action, result, actor, project, detail.
pub fn render(lines: &[Line]) -> String {
    let mut out = String::new();
    for l in lines {
        let detail = if l.detail.is_null() {
            String::new()
        } else {
            l.detail.to_string()
        };
        let project = if l.project.is_empty() {
            "-".to_owned()
        } else {
            crate::names::clean(&l.project, 40)
        };
        let _ = writeln!(
            out,
            "{}  {:<18} {:<8} {:<14} {:<16} {detail}",
            crate::names::clean(&l.time, 40),
            crate::names::clean(&l.action, 40),
            crate::names::clean(&l.result, 16),
            crate::names::clean(&l.actor.label(), 60),
            project
        );
    }
    out
}

impl crate::lead::Crew<'_> {
    /// Appends one line about `project` (empty: crew-wide or the manager)
    /// and `session`, with this command's actor and crew.toml. A write that
    /// fails is a warning on stderr: the action already happened.
    pub fn audit(
        &self,
        action: &str,
        project: &str,
        session: Option<&str>,
        result: &str,
        detail: Value,
    ) {
        let mut line = Line::new(self.host.now(), action, result, ActorView::of(self.actor));
        project.clone_into(&mut line.project);
        line.session = session.map(str::to_owned);
        line.config = Some(self.config_path.display().to_string());
        line.detail = detail;
        if let Err(e) = append(&self.state, &line) {
            eprintln!("beagle crew: warning: audit log: {e}");
        }
    }

    /// Audits a refusal by a limit (`limit`: `STOP`, `max_leads`,
    /// `max_restarts_per_day`, `role`) and returns `message` as the error.
    pub(crate) fn refuse(
        &self,
        project: &str,
        limit: &str,
        message: String,
        mut detail: Value,
    ) -> String {
        if let Value::Object(map) = &mut detail {
            map.insert("limit".to_owned(), Value::from(limit));
        } else {
            detail = serde_json::json!({ "limit": limit });
        }
        self.audit("limit.refused", project, None, "refused", detail);
        message
    }
}

/// The first line of an error, for an audit detail (a screen capture
/// stays out of the log).
pub fn first_line(e: &str) -> String {
    let line = e.lines().next().unwrap_or_default();
    line.chars().take(300).collect()
}
