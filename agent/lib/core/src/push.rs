//! agentd as a phone push source: a run that ends `failed` or `timedout`
//! becomes one record in `$XDG_STATE_HOME/beagle/events/agent.jsonl`, which
//! `beagle serve` follows and pushes to the Beagle app (`docs/serve-push.md`
//! at the repo root is the contract, section "agent").
//!
//! The record carries the project, agent, run id, state and a short
//! headline: never the run's log, params or environment. Writing it is best
//! effort and never fails or delays the run; `BEAGLE_EVENTS=0` turns it off.
//! A run gets at most one record, even if it is finalized twice (a daemon
//! restart): [`append_once`] skips a run the spool already names.

use std::io;
use std::path::Path;

use beagle_utils::events::{self, Kind, Record};
use chrono::{DateTime, SecondsFormat, Utc};

use crate::types::{Run, RunState};

/// The tool name in records and the spool's file name.
pub const TOOL: &str = "agent";

/// The one event kind: a run failed or timed out.
pub const RUN_FAILED: &str = "run_failed";

/// agentd's events, in the order the app lists them.
pub const CATALOG: [Kind; 1] = [Kind {
    kind: RUN_FAILED,
    label: "A run failed or timed out",
    default: true,
    sound: true,
}];

/// A headline longer than this is cut (with `…`), like the Mac's banner.
pub const MAX_HEADLINE_CHARS: usize = 240;

/// The app link for a run: `beagle://agent/runs/<id>` (run ids are
/// `<agent>-<timestamp>-<hex>`, already safe in a URL path).
#[must_use]
pub fn link(run_id: &str) -> String {
    format!("beagle://agent/runs/{run_id}")
}

/// The record for `run` ending in `state` at `now`, or `None` unless the
/// state is `failed` or `timedout`. `exit_code` is the process's, when it
/// exited on its own; `headline` is the run's own announcement
/// (`notify.txt`), when it wrote one.
#[must_use]
pub fn record(
    run: &Run,
    state: RunState,
    exit_code: Option<i32>,
    headline: Option<&str>,
    now: DateTime<Utc>,
) -> Option<Record> {
    let what = match state {
        RunState::Failed if run.started_at.is_none() => "✖ Failed to start".to_owned(),
        RunState::Failed => format!("✖ Failed after {}", took(run, now)),
        RunState::TimedOut => format!("⏱ Timed out after {}", took(run, now)),
        _ => return None,
    };
    let body = match headline.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => cut(h),
        None => match (state, exit_code) {
            (RunState::TimedOut, _) => "Stopped at its time limit.".to_owned(),
            (_, Some(code)) => format!("Exited with code {code}."),
            _ if run.started_at.is_none() => "It never started; the run's log says why.".to_owned(),
            _ => "Its session ended without an exit code.".to_owned(),
        },
    };
    Some(Record {
        v: events::VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        time: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        tool: TOOL.to_owned(),
        kind: RUN_FAILED.to_owned(),
        project: run.project.clone(),
        project_title: run.project.clone(),
        task: Some(run.id.clone()),
        task_title: Some(run.agent.clone()),
        title: format!("Agent · {}/{}", run.project, run.agent),
        subtitle: what,
        body,
        link: link(&run.id),
        rex: None,
    })
}

/// Appends `record` to its spool in `dir` unless the spool (or its rotated
/// copy) already holds a record for the same run. Returns whether it wrote.
///
/// # Errors
/// The I/O error from the append.
pub fn append_once(dir: &Path, record: &Record) -> io::Result<bool> {
    let spool = events::spool(dir, &record.tool);
    let seen = [events::rotated(&spool), spool].iter().any(|path| {
        std::fs::read_to_string(path).is_ok_and(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Record>(line).ok())
                .any(|r| r.tool == record.tool && r.task == record.task)
        })
    });
    if seen {
        return Ok(false);
    }
    events::append(dir, record)?;
    Ok(true)
}

/// Writes `record` to the spool, fire and forget: off with
/// `BEAGLE_EVENTS=0`, once per run, and every failure is silent.
pub fn emit(record: &Record) {
    if !events::enabled() {
        return;
    }
    if let Some(dir) = events::dir() {
        let _ = append_once(&dir, record);
    }
}

/// How long the run took until `now`, from when it started (or was queued).
fn took(run: &Run, now: DateTime<Utc>) -> String {
    let started = run.started_at.unwrap_or(run.created_at);
    beagle_utils::duration::human_duration((now - started).num_seconds())
}

/// `text` cut to [`MAX_HEADLINE_CHARS`].
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_HEADLINE_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(MAX_HEADLINE_CHARS).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "tests/push.rs"]
mod tests;
