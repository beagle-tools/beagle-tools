//! What a finished sandbox run means to agentd: its exit code mapped to a
//! run state, its stop reason as an `ERROR` line (so `beagle agent errors`
//! groups sandbox stops by reason, not as bare failures), the headline for
//! the banner and the phone, a `result.md` handover, its spend, and — on
//! `done` — the steps it triggers.

use std::fmt::Write as _;
use std::path::Path;

use agent_core::state::Store;
use agent_core::types::{AgentSpec, Run, RunState, Trigger};
use serde_json::Value;
use tracing::warn;

use super::LINK;

/// How one `beagle sandbox run`/`resume` exit code ends the agentd run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub state: RunState,
    /// The sandbox's stop reason (`done`, `budget`, …).
    pub reason: String,
    /// What a person does next, for the `ERROR` line and the push.
    pub next: &'static str,
}

/// The sandbox's exit codes (`sandbox/README.md`, "When it stops") mapped to
/// agentd states. Its own `timeout` is a time-out; `killed` (a person ran
/// `beagle sandbox stop`) is a kill, which `errors` does not count.
pub(crate) fn outcome(exit_code: Option<i32>) -> Outcome {
    let (state, reason, next) = match exit_code {
        Some(0) => (RunState::Succeeded, "done", "review the draft PRs"),
        Some(1) => (
            RunState::Failed,
            "failed",
            "it could not start: read `beagle sandbox logs <id>`, fix, resume",
        ),
        Some(10) => (
            RunState::Failed,
            "blocked_auth",
            "fix the credential (`beagle sandbox auth status`), then resume",
        ),
        Some(11) => (
            RunState::Failed,
            "critical_command",
            "read the checkpoint, tighten the plan, then resume",
        ),
        Some(12) => (
            RunState::Failed,
            "budget",
            "raise plan.budget in the manifest, then resume",
        ),
        Some(13) => (
            RunState::TimedOut,
            "timeout",
            "give plan.budget more time in the manifest, then resume",
        ),
        Some(14) => (
            RunState::Failed,
            "no_progress",
            "read the checkpoint, clarify the plan, then resume",
        ),
        Some(15) => (
            RunState::Failed,
            "agent_blocked",
            "answer it in the plan (its Stop when / Context), then resume",
        ),
        Some(16) => (RunState::Killed, "killed", "resume when ready"),
        Some(code) => {
            return Outcome {
                state: RunState::Failed,
                reason: format!("exit {code}"),
                next: "read the run's log",
            }
        }
        None => (
            RunState::Failed,
            "no exit code",
            "the run ended without one: read its log",
        ),
    };
    Outcome {
        state,
        reason: reason.to_owned(),
        next,
    }
}

/// What the sandbox's `state.json` says about the run, as far as agentd
/// uses it. Every field is optional: an old or unreadable file gives none.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Report {
    pub id: Option<String>,
    pub detail: Option<String>,
    pub cost_usd: Option<f64>,
    pub rounds: Option<i64>,
    /// The draft PRs opened, as URLs, in stack order.
    pub prs: Vec<String>,
}

impl Report {
    /// Parses `state.json`'s text.
    pub(crate) fn parse(text: &str) -> Self {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return Self::default();
        };
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        Self {
            id: s("id"),
            detail: s("detail").filter(|d| !d.trim().is_empty()),
            cost_usd: v.get("cost_usd").and_then(Value::as_f64),
            rounds: v.get("round").and_then(Value::as_i64),
            prs: v
                .get("stack")
                .and_then(Value::as_array)
                .map(|prs| {
                    prs.iter()
                        .filter_map(|p| p.get("url").and_then(Value::as_str))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// Reads it through the run's link to its sandbox run folder.
    pub(crate) fn read(data_dir: &Path) -> Self {
        let mut report = std::fs::read_to_string(data_dir.join(LINK).join("state.json"))
            .map(|t| Self::parse(&t))
            .unwrap_or_default();
        if report.id.is_none() {
            report.id = super::linked_id(data_dir);
        }
        report
    }
}

/// The file in a resumed run's data dir holding the sandbox's spend and
/// rounds when the run started.
const BASELINE: &str = "sandbox-before.json";

/// What the sandbox run had spent before this agentd run resumed it.
/// `state.json` adds up every attempt; without this, a resumed run would
/// record the earlier attempts' spend again.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Baseline {
    pub cost_usd: Option<f64>,
    pub rounds: Option<i64>,
}

impl Baseline {
    /// Records the linked sandbox run's spend so far in `data_dir`, once:
    /// a second call (the run spawned again) keeps the first.
    pub(crate) fn save(data_dir: &Path) {
        let path = data_dir.join(BASELINE);
        if path.exists() {
            return;
        }
        let report = Report::read(data_dir);
        let json = serde_json::json!({ "cost_usd": report.cost_usd, "round": report.rounds });
        if let Err(e) = std::fs::write(&path, json.to_string()) {
            warn!(dir = %data_dir.display(), error = %e, "record sandbox spend before resume");
        }
    }

    /// The baseline saved in `data_dir`; none for a fresh run.
    pub(crate) fn load(data_dir: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(data_dir.join(BASELINE)) else {
            return Self::default();
        };
        let report = Report::parse(&text);
        Self {
            cost_usd: report.cost_usd,
            rounds: report.rounds,
        }
    }

    /// This attempt's own spend and rounds: `report`'s totals less the
    /// baseline, never below zero.
    pub(crate) fn attempt(&self, report: &Report) -> (Option<f64>, Option<i64>) {
        let cost = report
            .cost_usd
            .map(|c| (c - self.cost_usd.unwrap_or(0.0)).max(0.0));
        let rounds = report.rounds.map(|r| (r - self.rounds.unwrap_or(0)).max(0));
        (cost, rounds)
    }
}

/// The `ERROR` line for a run that did not end `done`; `None` for `done`.
pub(crate) fn error_line(out: &Outcome, report: &Report, exit_code: Option<i32>) -> Option<String> {
    if out.state == RunState::Succeeded {
        return None;
    }
    let mut line = format!("ERROR sandbox: stopped {}", out.reason);
    if let Some(code) = exit_code {
        let _ = write!(line, " (exit {code})");
    }
    if let Some(id) = &report.id {
        let _ = write!(line, ", run {id}");
    }
    if let Some(detail) = &report.detail {
        let _ = write!(line, ": {}", one_line(detail));
    }
    let _ = write!(line, " — next: {}", out.next);
    Some(line)
}

/// The banner and phone headline (`notify.txt`).
pub(crate) fn headline(out: &Outcome, report: &Report) -> String {
    if out.state == RunState::Succeeded {
        return match report.prs.len() {
            0 => "Sandbox done".to_owned(),
            1 => "Sandbox done: 1 draft PR".to_owned(),
            n => format!("Sandbox done: {n} draft PRs"),
        };
    }
    match &report.detail {
        Some(detail) => format!("Sandbox stopped {}: {}", out.reason, one_line(detail)),
        None => format!("Sandbox stopped {}: {}", out.reason, out.next),
    }
}

/// `result.md`: the handover the next step (or a person) reads.
pub(crate) fn result_md(out: &Outcome, report: &Report) -> String {
    let mut md = format!("# Sandbox run: {}\n\n", out.reason);
    if let Some(id) = &report.id {
        let _ = writeln!(
            md,
            "- sandbox run: `{id}` (`beagle sandbox ls`, `beagle sandbox logs {id}`)"
        );
        md.push_str("- run folder: `sandbox/` in this data dir (checkpoint.md, out/, logs/)\n");
    }
    if let Some(detail) = &report.detail {
        let _ = writeln!(md, "- detail: {}", one_line(detail));
    }
    if out.state != RunState::Succeeded {
        let _ = writeln!(md, "- next: {}", out.next);
    }
    if !report.prs.is_empty() {
        md.push_str("\n## Draft PRs\n\n");
        for url in &report.prs {
            let _ = writeln!(md, "- {url}");
        }
    }
    md
}

/// Finishes a sandbox run: records spend, the `ERROR` line, `notify.txt`
/// (unless one is there) and `result.md`, and on `done` queues the steps
/// in the manifest's `triggers`, as children of this run with its params.
/// Returns the state the run ends in. Best effort past the state: a
/// failure is logged, never raised.
pub(crate) fn finish(
    store: &Store,
    spec: Option<&AgentSpec>,
    run: &Run,
    data_dir: &Path,
    exit_code: Option<i32>,
) -> RunState {
    let out = outcome(exit_code);
    let report = Report::read(data_dir);
    let (cost, rounds) = Baseline::load(data_dir).attempt(&report);
    if cost.is_some() || rounds.is_some() {
        if let Err(e) = store.record_usage(&run.id, cost, rounds, None) {
            warn!(run = %run.id, error = %e, "record sandbox spend");
        }
    }
    if let Some(line) = error_line(&out, &report, exit_code) {
        if let Err(e) = store.insert_event(&run.id, "raw", Some(&line)) {
            warn!(run = %run.id, error = %e, "record sandbox stop reason");
        }
    }
    let notify = data_dir.join("notify.txt");
    if !notify.exists() {
        let _ = std::fs::write(&notify, headline(&out, &report));
    }
    let _ = std::fs::write(data_dir.join("result.md"), result_md(&out, &report));
    if out.state == RunState::Succeeded {
        for next in spec.map(|s| s.triggers.as_slice()).unwrap_or_default() {
            queue_next(store, run, next);
        }
    }
    out.state
}

/// Queues `next` (same project) as a child of `run`, with `run`'s params.
fn queue_next(store: &Store, run: &Run, next: &str) {
    let queued = store.create_pending_run(
        &run.project,
        next,
        Trigger::Manual,
        Some(&run.id),
        run.params.as_deref(),
        None,
    );
    let note = match &queued {
        Ok(child) => format!("sandbox done: queued {}/{next} ({})", run.project, child.id),
        Err(e) => format!("ERROR sandbox: could not queue {}/{next}: {e}", run.project),
    };
    let kind = if queued.is_ok() { "note" } else { "raw" };
    if let Err(e) = store.insert_event(&run.id, kind, Some(&note)) {
        warn!(run = %run.id, error = %e, "record sandbox trigger");
    }
}

/// `text` on one line, at most 300 characters.
fn one_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = joined.chars().take(300).collect();
    if joined.chars().count() > 300 {
        out.push('…');
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "../tests/sandbox_finish.rs"]
mod tests;
