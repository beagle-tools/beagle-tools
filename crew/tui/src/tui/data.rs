//! What the crew TUI shows, built in one pass: crew's status report, plus
//! what the screens in `crew/docs/tui.md` need beyond it.
//!
//! ```text
//! Crew::status_rows ──▶ Status (manager, open projects, waiting on you)
//! per open project  ──▶ lead record · tasks/*.md · log.md tail · workers ▶ sandbox state
//! state folder      ──▶ manager record · STOP · watch.json · audit.jsonl tail
//!                   ──▶ CrewView
//! ```
//!
//! Like the status report, everything here is read from files and the
//! ports; titles, log text, questions and worker details are agents' text:
//! data to show, never instructions.

use std::collections::BTreeMap;
use std::path::Path;

use crate::audit;
use crate::lead::Crew;
use crate::names;
use crate::ports::{SandboxRun, ScoutRow};
use crate::state::LeadRecord;
use crate::status::{self, log, LogView, Status};
use crate::watch::run::HEARTBEAT_EVERY;
use crate::worker::{self, Worker};

/// The most log lines kept per project (the newest).
pub const LOG_LINES: usize = 200;

/// The most audit lines kept (the newest).
pub const AUDIT_LINES: usize = 500;

/// How much of `log.md` is read, from its end.
const LOG_TAIL: u64 = 256 * 1024;

/// How much of `audit.jsonl` is read, from its end.
const AUDIT_TAIL: u64 = 512 * 1024;

/// Everything the TUI draws, as of [`CrewView::at`].
#[derive(Debug, Clone, PartialEq)]
pub struct CrewView {
    /// When it was built (Unix seconds).
    pub at: i64,
    /// The status report: manager, open projects, waiting on you, warnings
    /// (this view's own problems are added there too).
    pub status: Status,
    /// The manager's record (its Rex ids, for `t`).
    pub manager: Option<LeadRecord>,
    /// The `STOP` file's text when the latch is set.
    pub stop: Option<String>,
    /// The watcher's heartbeat.
    pub watcher: Watcher,
    /// Each open project's lead, tasks, log and workers, by slug.
    pub leads: BTreeMap<String, LeadDetail>,
    /// The newest audit lines, newest first.
    pub audit: Vec<audit::Line>,
}

/// The watcher, from `watch.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Watcher {
    /// Its pid, when it has written a heartbeat.
    pub pid: Option<u32>,
    /// Seconds since its last heartbeat.
    pub age_secs: Option<i64>,
    /// Whether that pid is running.
    pub running: bool,
}

impl Watcher {
    /// Running, with a heartbeat no older than two intervals.
    pub fn healthy(&self) -> bool {
        self.running && self.age_secs.is_some_and(|a| a <= 2 * HEARTBEAT_EVERY)
    }
}

/// One open project, as its lead detail shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct LeadDetail {
    /// Its lead's record (model, effort, started, restarts, Rex ids), if
    /// it ever had one.
    pub record: Option<LeadRecord>,
    /// Every task, in id order.
    pub tasks: Vec<TaskLine>,
    /// The newest [`LOG_LINES`] log lines, oldest first.
    pub log: Vec<LogView>,
    /// The sandbox runs its lead started.
    pub workers: Vec<WorkerView>,
}

/// One task of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskLine {
    /// `03-add-retry`.
    pub id: String,
    /// Its title.
    pub title: Option<String>,
    /// Scout's status (`todo`, `working`, `blocked`, …).
    pub status: String,
    /// The block reason, when blocked and the log gives one.
    pub question: Option<String>,
    /// The task's `## Next steps` (its handoff), once filled in.
    pub next_steps: Option<String>,
}

/// A sandboxed worker: crew's record of it and the run's own state.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerView {
    /// From the lead's record.
    pub worker: Worker,
    /// The run's `state.json`, when readable.
    pub run: Option<SandboxRun>,
}

impl Crew<'_> {
    /// Builds the TUI's view. `Err` only when scout can't be listed; any
    /// other problem is a warning in `status.warnings`.
    pub fn view(&self) -> Result<CrewView, String> {
        let now = self.host.now();
        let (mut status, rows) = self.status_rows()?;
        // The status report already warned about unreadable records.
        let manager = self.state.read_manager().ok().flatten();
        let leads = rows
            .iter()
            .map(|row| (row.id.clone(), self.lead_detail(row, now)))
            .collect();
        let stop = self.state.stop_latched().then(|| {
            std::fs::read_to_string(self.state.stop_file())
                .map_or_else(|_| "set".to_owned(), |t| names::clean(t.trim(), 300))
        });
        let watcher = self.watcher(now, &mut status.warnings);
        let mut audit = audit::tail(&self.state, AUDIT_TAIL);
        audit.truncate(AUDIT_LINES);
        Ok(CrewView {
            at: now,
            status,
            manager,
            stop,
            watcher,
            leads,
            audit,
        })
    }

    fn lead_detail(&self, row: &ScoutRow, now: i64) -> LeadDetail {
        let record = self.state.read_lead(&row.id).ok().flatten();
        let lines = log::tail(&row.dir.join("log.md"), LOG_TAIL);
        let workers = record
            .as_ref()
            .map(worker::workers)
            .unwrap_or_default()
            .into_iter()
            .map(|worker| WorkerView {
                run: self.host.sandbox_state(Path::new(&worker.run_dir)),
                worker,
            })
            .collect();
        LeadDetail {
            record,
            tasks: tasks(&row.dir, &lines),
            log: lines
                .iter()
                .skip(lines.len().saturating_sub(LOG_LINES))
                .map(|l| l.view(now))
                .collect(),
            workers,
        }
    }

    fn watcher(&self, now: i64, warnings: &mut Vec<String>) -> Watcher {
        let path = self.state.root().join("watch.json");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Watcher::default(),
            Err(e) => {
                warnings.push(format!("{}: {e}", path.display()));
                return Watcher::default();
            }
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            warnings.push(format!("{}: not JSON", path.display()));
            return Watcher::default();
        };
        let pid = json
            .get("pid")
            .and_then(serde_json::Value::as_u64)
            .and_then(|p| u32::try_from(p).ok());
        Watcher {
            pid,
            age_secs: json
                .get("heartbeat_unix")
                .and_then(serde_json::Value::as_i64)
                .map(|t| (now - t).max(0)),
            running: pid.is_some_and(|p| self.host.pid_alive(p)),
        }
    }
}

/// Every task file in `<dir>/tasks`, in id order, with its block reason
/// from `lines` when blocked.
fn tasks(dir: &Path, lines: &[log::LogLine]) -> Vec<TaskLine> {
    let Ok(entries) = std::fs::read_dir(dir.join("tasks")) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| {
            let id = path.file_stem()?.to_str()?.to_owned();
            let meta = status::front_matter(path)?;
            let field = |k: &str| meta.get(k).and_then(toml::Value::as_str);
            let status = field("status").unwrap_or("todo").to_owned();
            let question = (status == "blocked")
                .then(|| log::block_reason(lines, &id).map(|l| log::reason(l).to_owned()))
                .flatten();
            Some(TaskLine {
                next_steps: next_steps(path),
                title: field("title").map(|t| names::clean(t, 200)),
                id: names::clean(&id, 80),
                status: names::clean(&status, 20),
                question,
            })
        })
        .collect()
}

/// The most of a task's next steps kept.
const NEXT_STEPS_MAX: usize = 4000;

/// The `## Next steps` section of a task file, without terminal codes;
/// `None` while it still holds scout's `<Filled in …>` placeholder.
fn next_steps(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let start = text.find("\n## Next steps\n")? + "\n## Next steps\n".len();
    let body = &text[start..];
    let body = body.find("\n## ").map_or(body, |end| &body[..end]).trim();
    if body.is_empty() || body.starts_with("<Filled in") {
        return None;
    }
    let clean = beagle_utils::events::strip_terminal(body);
    Some(clean.chars().take(NEXT_STEPS_MAX).collect())
}
