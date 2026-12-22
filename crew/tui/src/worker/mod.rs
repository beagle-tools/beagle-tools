//! Sandboxed workers (`crew/docs/design.md`, "Workers"): `beagle crew
//! worker run|resume`, which a lead uses in place of `beagle sandbox`
//! (denied to it), and what the watcher does when one stops.
//!
//! ```text
//! worker run <plan> [--task NN]  (lead only, its own project)
//!   STOP? ▶ <p>.lock ▶ max_workers_per_lead ▶ model/effort into a copy of the plan
//!   ▶ beagle sandbox plan check ▶ beagle sandbox run --detach --scout-project P --scout-task T
//!   ▶ workers[] += {sandbox_id, task, run_dir, attempts 1, status running} ▶ audit worker.run
//! worker resume <id> [--plan edited.md]  (lead only, its own worker)
//!   STOP? ▶ <p>.lock ▶ stopped, not done ▶ resumes per task < max_auto_resumes
//!   ▶ Budget increase within max_extra_spend ▶ beagle sandbox resume --detach ▶ audit worker.resume
//!   (a cap refusal: limit.refused, and the task is blocked for the user)
//! watcher: sandbox spool event or a 10 s poll ▶ state.json says stopped at attempt N
//!   ▶ (id, N) not handled yet ▶ audit worker.stop_seen ▶ the stop table (stops.rs)
//!   ▶ the lead's line saved in untold[] ▶ typed once the lead is free (tell.rs)
//! ```
//!
//! Each worker is one entry in its lead's record (`workers[]`), written
//! under the project's lock. Caps are counted per scout task across the
//! lead's workers.

pub(crate) mod cli;
mod start;
mod stops;
mod tell;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::state::LeadRecord;

pub use stops::{decide, Action};

/// The sandbox's default `## Budget` spend (`sandbox/README.md`).
pub const DEFAULT_BUDGET_USD: f64 = 20.0;

/// The longest stop summary crew passes on (it is the sandbox's, and
/// partly the agent's, text).
pub const MAX_SUMMARY: usize = 120;

/// `running`: started or resumed, no stop seen yet.
pub const RUNNING: &str = "running";

/// One sandboxed worker in a lead's record (`workers[]`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Worker {
    /// The sandbox id.
    #[serde(default)]
    pub sandbox_id: String,
    /// The scout task it reports into, as given to the sandbox.
    #[serde(default)]
    pub task: String,
    /// Its run folder.
    #[serde(default)]
    pub run_dir: String,
    /// The current attempt (1 for a new run).
    #[serde(default = "one")]
    pub attempts: u32,
    /// Resumes the watcher made.
    #[serde(default)]
    pub auto_resumes: u32,
    /// Resumes the lead made through crew.
    #[serde(default)]
    pub resumes: u32,
    /// USD added to its Budget by resumes.
    #[serde(default)]
    pub extra_spend_usd: f64,
    /// The `## Budget` spend in force.
    #[serde(default)]
    pub budget_usd: f64,
    /// `running`, else the last stop reason (`done`, `agent_blocked`, …,
    /// `failed`, `crashed`).
    #[serde(default)]
    pub status: String,
    /// `no_progress` stops seen.
    #[serde(default)]
    pub no_progress: u32,
    /// Attempts whose stop crew has handled (de-duplication).
    #[serde(default)]
    pub handled: Vec<u32>,
    /// `[crew] Worker …` lines for the lead not typed yet: they wait for
    /// the lead to be running with an empty input box and no relayed
    /// answer pending to it (`tell.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untold: Vec<String>,
    /// Who asked it to stop (`stop --all`), so its `killed` is expected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_requested: Option<String>,
    /// RFC 3339.
    #[serde(default)]
    pub started_at: String,
    /// Keys from later versions, kept untouched.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn one() -> u32 {
    1
}

/// The workers in a lead's record (entries that don't parse are skipped,
/// and kept by [`set_workers`] only if they parse).
pub fn workers(rec: &LeadRecord) -> Vec<Worker> {
    rec.extra
        .get("workers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|w| serde_json::from_value(w.clone()).ok())
        .collect()
}

/// Writes `workers` into the record (not to disk).
pub fn set_workers(rec: &mut LeadRecord, workers: &[Worker]) {
    rec.extra.insert(
        "workers".to_owned(),
        serde_json::to_value(workers).unwrap_or(Value::Array(Vec::new())),
    );
}

/// A scout task as a key for the caps: its number (`03-add-retry`, `3`
/// and `03` are the same task), else the text.
pub fn task_key(task: &str) -> String {
    let digits: String = task.chars().take_while(char::is_ascii_digit).collect();
    match digits.parse::<u32>() {
        Ok(n) => format!("{n:02}"),
        Err(_) => task.to_owned(),
    }
}

/// What a task's workers have used of the caps: resumes (by anyone,
/// through crew) and USD added.
pub fn used(workers: &[Worker], task: &str) -> (u32, f64) {
    let key = task_key(task);
    workers
        .iter()
        .filter(|w| task_key(&w.task) == key)
        .fold((0, 0.0), |(n, usd), w| {
            (n + w.resumes + w.auto_resumes, usd + w.extra_spend_usd)
        })
}

/// The plan's spend limit: the first `$N` in `## Budget`, else the
/// sandbox's default.
pub fn budget_usd(plan: &str) -> f64 {
    let mut in_budget = false;
    for line in plan.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            in_budget = h.trim() == "Budget";
            continue;
        }
        if !in_budget {
            continue;
        }
        for word in line.split(|c: char| c.is_whitespace() || c == ',') {
            if let Some(n) = word.strip_prefix('$') {
                if let Ok(usd) = n.trim_end_matches('.').parse::<f64>() {
                    if usd.is_finite() && usd >= 0.0 {
                        return usd;
                    }
                }
            }
        }
    }
    DEFAULT_BUDGET_USD
}
