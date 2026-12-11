//! What the host shows of a run while it works: `<run>/status.json` and
//! the scout mirror ([`super::mirror`]).
//!
//! The design had a sidecar container write `status.json`. The runner
//! already holds everything that file says (round, spend, stop reason) and
//! reads the scout folder through its mount, and its stream callback
//! ticks about once a second even while claude is quiet, so it writes the
//! file itself: no second container, nothing more in the pod, and the file
//! sits outside `out/`, where the agent can't forge it.
//!
//! ```text
//! Runner::save (every state.json write) ─▶ Reporter::saved ─┐  event line on a new
//! stream callback, ≤ every 10 s        ─▶ Reporter::beat  ─┤  status or round
//!                                                           ▼
//!                       status.json (heartbeat, round, task, stop reason)
//!                       mirror::sync ─▶ <store>/sandbox-<id>/
//!                       or, with a lead's task (`state.scout_project`):
//!                       target::sync ─▶ <store>/<P>/log.md lines + links on <T>
//! ```

use std::fs;
use std::io::Write as _;
use std::time::Duration;

use serde::Serialize;

use super::folder::{Layout, Log, State, Status};
use super::forward::{self, Forwarder};
use super::mirror::{self, Store, Synced};
use super::target::Target;

/// The status file in the run folder.
pub(crate) const STATUS: &str = "status.json";
/// How often the heartbeat writes while a round streams.
pub(crate) const BEAT: Duration = Duration::from_secs(10);

/// `status.json`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct StatusFile {
    pub id: String,
    /// RFC 3339; older than a minute or so while `running` means the
    /// runner is gone.
    pub heartbeat: String,
    pub status: Status,
    pub attempt: u32,
    pub round: u32,
    pub max_rounds: u32,
    pub cost_usd: f64,
    /// The scout task being worked, from the agent's project.
    pub task: Option<Task>,
    /// `[closed, all]` scout tasks.
    pub tasks: [usize; 2],
    /// The summary of the agent's last `out/progress.jsonl` line.
    pub progress: Option<String>,
    pub stop_reason: Option<String>,
    pub detail: Option<String>,
    /// The scout project the run mirrors to: `sandbox-<id>`, or the
    /// lead's project it reports into.
    pub scout_project: String,
    /// The lead's task it reports into; `None` with its own project.
    pub scout_task: Option<String>,
    /// Why the last mirror failed, if it did.
    pub mirror_error: Option<String>,
}

/// A scout task as `status.json` names it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct Task {
    /// The file stem, `03-add-retry`.
    pub id: String,
    pub title: String,
    pub status: String,
}

/// Writes `status.json`, the event lines and the mirror.
pub(crate) struct Reporter {
    store: Box<dyn Store>,
    /// The plan's title, for the project the runner seeds.
    title: String,
    /// The last `(status, round)` an event line was written for.
    seen: Option<(Status, u32)>,
    /// When the last beat wrote, as the runner's clock's elapsed time.
    last_beat: Option<Duration>,
    /// The last mirror problem logged, so it is said once.
    said: Option<String>,
    /// What went into a lead's task so far.
    forwarded: Forwarder,
}

impl Reporter {
    pub(crate) fn new(store: Box<dyn Store>, title: &str) -> Self {
        Self {
            store,
            title: title.to_owned(),
            seen: None,
            last_beat: None,
            said: None,
            forwarded: Forwarder::default(),
        }
    }

    /// The real one: the store `beagle scout root` names (this binary
    /// asks), the plan's title for the seeded project.
    pub(crate) fn for_run(plan: &str) -> Self {
        let store = mirror::BeagleScout {
            beagle: std::env::current_exe().unwrap_or_else(|_| "beagle".into()),
            found: None,
        };
        let title = crate::plan::title(plan).unwrap_or_else(|| "a plan".to_owned());
        Self::new(Box::new(store), &title)
    }

    /// After every `state.json` write.
    pub(crate) fn saved(&mut self, layout: &Layout, state: &State, log: &Log) {
        if self.seen.is_none() {
            seed(layout, &state.id, &self.title);
        }
        let now = (state.status, state.round);
        if self.seen != Some(now) {
            if let Some(line) = event(state, self.seen) {
                append_event(layout, &line);
            }
            self.seen = Some(now);
        }
        self.write(layout, state, log);
    }

    /// From the stream callback: writes when [`BEAT`] has passed.
    pub(crate) fn beat(&mut self, layout: &Layout, state: &State, log: &Log, elapsed: Duration) {
        if self
            .last_beat
            .is_some_and(|t| elapsed.saturating_sub(t) < BEAT)
        {
            return;
        }
        self.last_beat = Some(elapsed);
        self.write(layout, state, log);
    }

    fn write(&mut self, layout: &Layout, state: &State, log: &Log) {
        let synced = self.store.root().and_then(|root| match Target::of(state) {
            Some(t) => forward::sync(&root, layout, state, &t, &mut self.forwarded),
            None => mirror::sync(&root, layout, &state.id),
        });
        let problem = match &synced {
            Ok(s) if !s.skipped.is_empty() => Some(format!("left out {}", s.skipped.join("; "))),
            Ok(_) => None,
            Err(e) => Some(e.clone()),
        };
        if problem.is_some() && problem != self.said {
            if let Some(p) = &problem {
                log.line(&format!("scout mirror: {p}"));
            }
        }
        self.said = problem;
        let file = status_file(layout, state, synced);
        if let Err(e) = write_status(layout, &file) {
            log.line(&format!("couldn't write {STATUS}: {e}"));
        }
    }
}

/// `status.json`'s contents now.
pub(crate) fn status_file(
    layout: &Layout,
    state: &State,
    synced: Result<Synced, String>,
) -> StatusFile {
    let (synced, mirror_error) = match synced {
        Ok(s) => (s, None),
        Err(e) => (Synced::default(), Some(e)),
    };
    StatusFile {
        id: state.id.clone(),
        heartbeat: crate::now_rfc3339(),
        status: state.status,
        attempt: state.attempt,
        round: state.round,
        max_rounds: state.max_rounds,
        cost_usd: state.cost_usd,
        task: synced
            .current
            .map(|(id, title, status)| Task { id, title, status }),
        tasks: [synced.tasks.0, synced.tasks.1],
        progress: last_progress(layout),
        stop_reason: state.stop_reason.clone(),
        detail: state.detail.clone(),
        scout_project: state
            .scout_project
            .clone()
            .unwrap_or_else(|| mirror::project_id(&state.id)),
        scout_task: state.scout_task.clone(),
        mirror_error,
    }
}

fn write_status(layout: &Layout, file: &StatusFile) -> std::io::Result<()> {
    let path = layout.root.join(STATUS);
    let tmp = layout.root.join(".status.json.tmp");
    let text = serde_json::to_string_pretty(file).map_err(std::io::Error::other)?;
    fs::write(&tmp, text + "\n")?;
    fs::rename(&tmp, path)
}

/// The agent's last progress summary: the last line of
/// `out/progress.jsonl` that parses, cut to 200 characters. Only the
/// file's tail is read.
fn last_progress(layout: &Layout) -> Option<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut f = fs::File::open(layout.out().join("progress.jsonl")).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(16 * 1024)))
        .ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    text.lines().rev().find_map(|l| {
        let v: serde_json::Value = serde_json::from_str(l).ok()?;
        let s = v.get("summary")?.as_str()?;
        Some(s.chars().take(200).collect())
    })
}

/// The project the agent keeps, made by the runner on the first save if
/// the agent doesn't have one yet (a resume keeps the old one).
fn seed(layout: &Layout, id: &str, title: &str) {
    let dir = mirror::source(layout, id);
    if dir.join("project.md").exists() {
        return;
    }
    let _ = fs::create_dir_all(dir.join("tasks"));
    let title = format!("Sandbox {id}: {title}");
    let created = crate::now_rfc3339();
    let mut front = toml::Table::new();
    front.insert("title".into(), title.into());
    front.insert("status".into(), "active".into());
    front.insert("created".into(), created.into());
    let front = toml::to_string(&front).unwrap_or_default();
    let body = "\n## Goal\n\nThe sandbox's plan, one task per step. The agent keeps this project; \
                the host mirrors it read-only.\n";
    let _ = fs::write(dir.join("project.md"), format!("+++\n{front}+++\n{body}"));
}

fn append_event(layout: &Layout, line: &str) {
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(layout.root.join(mirror::EVENTS))
    {
        let _ = writeln!(f, "{line}");
    }
}

/// The runner's log line for a move from `before` to `state`'s
/// `(status, round)`.
fn event(state: &State, before: Option<(Status, u32)>) -> Option<String> {
    let detail = state.detail.as_deref().unwrap_or("");
    let reason = state.stop_reason.as_deref().unwrap_or("?");
    let text = match state.status {
        Status::Starting if before.is_none() => {
            format!("runner: attempt {} starting", state.attempt)
        }
        Status::Running if before.map(|b| b.1) != Some(state.round) && state.round > 0 => {
            format!(
                "runner: round {} of {} started",
                state.round, state.max_rounds
            )
        }
        Status::Stopping => format!("runner: stopping: {reason} ({detail})"),
        Status::Stopped => {
            let push = state
                .push
                .as_deref()
                .map(|p| format!("; {p}"))
                .unwrap_or_default();
            format!(
                "runner: stopped: {reason}, exit {}{push}",
                state.exit_code.unwrap_or(0)
            )
        }
        Status::Failed => format!("runner: failed: {detail}"),
        _ => return None,
    };
    Some(mirror::log_line(&text))
}
