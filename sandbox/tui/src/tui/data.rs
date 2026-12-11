//! What the TUI shows, read from the run folders: one [`Row`] per run for
//! the list, and a [`Detail`] for the run that is open. Pure reads; the
//! clock and the "is this pid alive" check come in from the caller so tests
//! can pin them.
//!
//! ```text
//! <run>/run.toml  state.json  status.json  plan.md  checkpoint.md
//!       logs/runner.log ─┬─▶ Row    (list: status, round, spend, runtime, last event)
//!                        └─▶ Detail (status fields, checkpoint, PR stack, log tail)
//! ```

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Deserialize;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::run::folder::{self, Layout, State, Status};
use crate::run::report::STATUS;

/// Where a run is, as the list says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Health {
    Starting,
    Running,
    Stopping,
    /// Stopped and needs a person: `blocked_auth`, `agent_blocked`,
    /// `critical_command`.
    Blocked,
    Done,
    /// Stopped on a limit: `budget`, `timeout`, `no_progress`.
    Stopped,
    Killed,
    Failed,
    /// Not ended, but its runner is gone.
    Orphaned,
}

impl Health {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Stopped => "stopped",
            Self::Killed => "killed",
            Self::Failed => "failed",
            Self::Orphaned => "orphaned",
        }
    }

    /// Whether the runner is (or should be) working on it.
    pub(crate) fn live(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopping)
    }

    fn of(state: &State, runner_alive: bool) -> Self {
        if !state.status.ended() && !runner_alive {
            return Self::Orphaned;
        }
        match state.status {
            Status::Starting => Self::Starting,
            Status::Running => Self::Running,
            Status::Stopping => Self::Stopping,
            Status::Failed => Self::Failed,
            Status::Stopped => match state.stop_reason.as_deref() {
                Some("done") => Self::Done,
                Some("killed") => Self::Killed,
                Some("blocked_auth" | "agent_blocked" | "critical_command") => Self::Blocked,
                _ => Self::Stopped,
            },
        }
    }
}

/// One run on the list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub id: String,
    /// The plan's title (or its file name).
    pub title: String,
    pub health: Health,
    pub state: State,
    /// Seconds across every attempt.
    pub runtime: u64,
    /// The newest line of `runner.log`, without its timestamp.
    pub last_event: String,
}

/// `status.json`, read leniently: the runner writes it (`run::report`),
/// and a run from before it existed has none.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct StatusView {
    pub heartbeat: Option<String>,
    pub task: Option<TaskView>,
    pub tasks: [usize; 2],
    pub progress: Option<String>,
    pub scout_project: Option<String>,
    /// The lead's task the run reports into, when it does.
    pub scout_task: Option<String>,
    pub mirror_error: Option<String>,
}

/// The scout task `status.json` names.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct TaskView {
    pub id: String,
    pub title: String,
    pub status: String,
}

/// The open run's detail view.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Detail {
    pub status: StatusView,
    /// `checkpoint.md`, when the run has stopped at least once.
    pub checkpoint: Option<String>,
    /// The PR stack: the checkpoint's `prs`, else the plan's `## PRs`.
    pub stack: Vec<String>,
    /// `stack` came from the plan (nothing opened yet).
    pub stack_planned: bool,
    /// The last lines of `runner.log`.
    pub log: Vec<String>,
}

/// Every run under `home`, newest start first.
pub(crate) fn rows(home: &Path, now: OffsetDateTime, alive: &dyn Fn(u32) -> bool) -> Vec<Row> {
    let mut rows: Vec<Row> = folder::ids(home)
        .into_iter()
        .map(|id| row(home, &id, now, alive))
        .collect();
    rows.sort_by(|a, b| {
        b.state
            .started
            .cmp(&a.state.started)
            .then_with(|| a.id.cmp(&b.id))
    });
    rows
}

pub(crate) fn row(home: &Path, id: &str, now: OffsetDateTime, alive: &dyn Fn(u32) -> bool) -> Row {
    let layout = Layout::new(home, id);
    let (state, unreadable) = match folder::read_state(&layout) {
        Ok(s) => (s, None),
        Err(e) => (
            State {
                id: id.to_owned(),
                ..State::default()
            },
            Some(e),
        ),
    };
    let health = if unreadable.is_some() {
        Health::Failed
    } else {
        Health::of(&state, alive(state.pid))
    };
    let title = fs::read_to_string(layout.plan())
        .ok()
        .and_then(|t| crate::plan::title(&t))
        .or_else(|| folder::read_run_toml(&layout).ok().map(|r| r.plan))
        .unwrap_or_else(|| "-".to_owned());
    let last_event = unreadable.unwrap_or_else(|| {
        tail_lines(&layout.runner_log(), 1)
            .pop()
            .map(|l| strip_time(&l).to_owned())
            .unwrap_or_default()
    });
    Row {
        id: id.to_owned(),
        title,
        runtime: runtime(&state, health, now),
        health,
        state,
        last_event,
    }
}

/// Seconds the run has run: the earlier attempts, plus this one up to now
/// (or, once it has ended or lost its runner, its last write).
fn runtime(state: &State, health: Health, now: OffsetDateTime) -> u64 {
    let parse = |s: &str| OffsetDateTime::parse(s, &Rfc3339).ok();
    let end = if health.live() {
        Some(now)
    } else {
        parse(&state.updated)
    };
    let this = match (parse(&state.started), end) {
        (Some(start), Some(end)) => u64::try_from((end - start).whole_seconds()).unwrap_or(0),
        _ => 0,
    };
    state.elapsed_before + this
}

/// The open run's detail.
pub(crate) fn detail(home: &Path, id: &str, log_lines: usize) -> Detail {
    let layout = Layout::new(home, id);
    let status = fs::read_to_string(layout.root.join(STATUS))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let checkpoint = fs::read_to_string(layout.checkpoint()).ok();
    let (stack, stack_planned) = stack_of(&layout, id, checkpoint.as_deref());
    Detail {
        status,
        checkpoint,
        stack,
        stack_planned,
        log: tail_lines(&layout.runner_log(), log_lines),
    }
}

/// The PR stack: what `sbx-pr` has recorded in `out/stack.json` (live),
/// else `state.json`'s `stack` from the last stop, else the checkpoint's
/// `prs`; failing all of those, the plan's `## PRs`, marked planned.
fn stack_of(layout: &Layout, id: &str, checkpoint: Option<&str>) -> (Vec<String>, bool) {
    let repo = folder::read_run_toml(layout)
        .map(|r| r.repo)
        .unwrap_or_default();
    let mut opened = crate::run::stack::read(&layout.out(), id, &repo);
    if opened.is_empty() {
        opened = folder::read_state(layout)
            .map(|s| s.stack)
            .unwrap_or_default();
    }
    if !opened.is_empty() {
        let rows = opened
            .iter()
            .map(|p| format!("#{} {}", p.number, p.name))
            .collect();
        return (rows, false);
    }
    let from_checkpoint = checkpoint.map(prs).unwrap_or_default();
    if !from_checkpoint.is_empty() {
        return (from_checkpoint, false);
    }
    let plan = fs::read_to_string(layout.plan()).unwrap_or_default();
    (planned_prs(&plan), true)
}

/// The checkpoint frontmatter's `prs`: numbers (the runner's, from
/// `sbx-pr`), or strings or tables the agent added (`run::checkpoint`).
pub(crate) fn prs(checkpoint: &str) -> Vec<String> {
    let Some(rest) = checkpoint.trim_start().strip_prefix("+++") else {
        return Vec::new();
    };
    let Some(end) = rest.find("\n+++") else {
        return Vec::new();
    };
    let Ok(table) = rest[..end].parse::<toml::Table>() else {
        return Vec::new();
    };
    let Some(toml::Value::Array(items)) = table.get("prs") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| match v {
            toml::Value::String(s) => Some(s.clone()),
            toml::Value::Integer(n) => Some(format!("#{n}")),
            toml::Value::Table(t) => ["url", "branch", "title"]
                .iter()
                .find_map(|k| t.get(*k).and_then(toml::Value::as_str))
                .map(str::to_owned),
            _ => None,
        })
        .collect()
}

/// The plan's `## PRs` lines: the stack it intends.
pub(crate) fn planned_prs(plan: &str) -> Vec<String> {
    let mut lines = plan.lines().skip_while(|l| l.trim() != "## PRs").skip(1);
    let mut out = Vec::new();
    for line in lines.by_ref() {
        let line = line.trim();
        if line.starts_with("## ") {
            break;
        }
        if let Some(item) = line.strip_prefix("- ") {
            if !item.starts_with('<') {
                out.push(item.to_owned());
            }
        }
    }
    out
}

/// The last `n` lines of `path` (reads at most its last 64 KiB).
pub(crate) fn tail_lines(path: &Path, n: usize) -> Vec<String> {
    const WINDOW: u64 = 64 * 1024;
    let Ok(mut f) = fs::File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map_or(0, |m| m.len());
    let start = len.saturating_sub(WINDOW);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // cut mid-line
    }
    let skip = lines.len().saturating_sub(n);
    lines[skip..].iter().map(|l| (*l).to_owned()).collect()
}

/// A log line without its leading RFC 3339 stamp.
pub(crate) fn strip_time(line: &str) -> &str {
    match line.split_once(' ') {
        Some((stamp, rest)) if OffsetDateTime::parse(stamp, &Rfc3339).is_ok() => rest,
        _ => line,
    }
}

/// `1h02m`, `4m05s`, `12s`.
pub(crate) fn duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}h{m:02}m")
    } else if m > 0 {
        format!("{m}m{s:02}s")
    } else {
        format!("{s}s")
    }
}
