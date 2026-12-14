//! Live work that `beagle features off <tool>` refuses to cut short
//! (`feature_busy`), unless `--force` (then it is left to finish; nothing
//! is ever killed):
//!
//! - agentd runs pending or running: all of them for `agent`, else those of
//!   jobs that belong to the tool (`feature:`, `runner: sandbox`);
//! - `sandbox`: live sandbox runs;
//! - `crew`: a manager or lead session whose process is alive.
//!
//! Each is a cheap local read: agentd's `state.db` (read-only, never
//! created), the sandbox run folders, crew's lead records.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use agent_core::state::Store;
use crew::state::{LeadRecord, LeadState, StateDir};

/// Where live work is looked for.
#[derive(Debug, Clone)]
pub struct Sources {
    /// agentd's `state.db`.
    pub agentd_db: Option<PathBuf>,
    /// `$HOME` (sandbox run folders).
    pub home: PathBuf,
    /// crew's state folder.
    pub crew_state: Option<PathBuf>,
}

impl Sources {
    /// This process's sources.
    #[must_use]
    pub fn from_env(home: PathBuf) -> Self {
        Self {
            agentd_db: agent_core::paths::db_path().ok(),
            home,
            crew_state: StateDir::default_root(),
        }
    }
}

/// One line per piece of `tool`'s live work, each naming how to stop it.
#[must_use]
pub fn live_work(tool: &str, src: &Sources) -> Vec<String> {
    let mut out = agentd_runs(tool, src.agentd_db.as_deref());
    if tool == "sandbox" {
        out.extend(sandbox_runs(&src.home));
    }
    if tool == "crew" {
        out.extend(
            src.crew_state
                .as_deref()
                .map(crew_sessions)
                .unwrap_or_default(),
        );
    }
    out
}

/// The refusal for `tools`' live work, or `None` when there is none.
#[must_use]
pub fn refusal(tools: &[&str], src: &Sources) -> Option<String> {
    let lines: Vec<String> = tools.iter().flat_map(|t| live_work(t, src)).collect();
    if lines.is_empty() {
        return None;
    }
    Some(format!(
        "{} {} live work:\n  {}\nLet it finish or stop it, or turn off anyway with --force \
         (it is left to finish).",
        tools.join(", "),
        if tools.len() == 1 { "has" } else { "have" },
        lines.join("\n  ")
    ))
}

fn agentd_runs(tool: &str, db: Option<&Path>) -> Vec<String> {
    let Some(Ok(Some(store))) = db.filter(|p| p.is_file()).map(Store::open_read_only) else {
        return Vec::new();
    };
    let (Ok(pending), Ok(running)) = (store.pending_runs(), store.running_runs()) else {
        return Vec::new();
    };
    running
        .into_iter()
        .chain(pending)
        .filter(|run| {
            tool == "agent"
                || store
                    .get_agent(&run.project, &run.agent)
                    .ok()
                    .flatten()
                    .is_some_and(|spec| spec.belongs_to(tool))
        })
        .map(|run| {
            format!(
                "agent run {} ({}/{}, {}) — `beagle agent kill {}`",
                run.id, run.project, run.agent, run.state, run.id
            )
        })
        .collect()
}

fn sandbox_runs(home: &Path) -> Vec<String> {
    sandbox::view::runs(home, time::OffsetDateTime::now_utc())
        .into_iter()
        .filter(|r| r.live)
        .map(|r| {
            format!(
                "sandbox run {} ({}) — `beagle sandbox stop {}`",
                r.id, r.status, r.id
            )
        })
        .collect()
}

fn crew_sessions(root: &Path) -> Vec<String> {
    let state = StateDir::new(root);
    let manager = state.read_manager().ok().flatten();
    let leads = state
        .lead_projects()
        .into_iter()
        .filter_map(|p| state.read_lead(&p).ok().flatten());
    manager
        .into_iter()
        .chain(leads)
        .filter(is_live)
        .map(|r| format!("crew session {} — `beagle crew stop --all`", r.name))
        .collect()
}

/// A session in a live state whose recorded process still runs (one still
/// starting may not have a pid yet).
fn is_live(rec: &LeadRecord) -> bool {
    let live_state = matches!(
        rec.state,
        LeadState::Starting | LeadState::Alive | LeadState::Stopping | LeadState::Retiring
    );
    live_state && rec.pid.map_or(rec.state == LeadState::Starting, pid_alive)
}

fn pid_alive(pid: u32) -> bool {
    pid != 0
        && Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

#[cfg(test)]
#[path = "busy_tests.rs"]
mod tests;
