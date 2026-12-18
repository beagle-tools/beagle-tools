//! Turn pending runs into live tmux sessions — the "kubelet starts the pod"
//! step.

use std::path::PathBuf;
use std::process::Command;

use agent_core::state::Store;
use agent_core::types::{AgentSpec, Isolation, Run, RunState, Runner};
use agent_core::{ids, paths};
use anyhow::{bail, Context, Result};
use tracing::{debug, info, warn};

use crate::caps::{Kind, Slots};
use crate::runenv::JobPurpose;
use crate::runscript::build_run_script;
use crate::tmux;

/// Spawn every pending run whose agent spec still exists, oldest first,
/// within the fleet-wide caps (`caps`): a run over its kind's cap stays
/// `Pending` for a later pass. Per-run failures finalize that run as
/// `Failed` (with an explanatory event) and never abort the pass. A run
/// whose job belongs to a tool that is switched off (`is_on` says no,
/// `AgentSpec::switched_off_by`) stays `Pending` until it is on again.
pub fn spawn_pending(
    store: &Store,
    notify_cfg: &crate::notify::NotifyConfig,
    is_on: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let mut slots = live_slots(store)?;
    for run in store.pending_runs()? {
        let spec = store.get_agent(&run.project, &run.agent)?;
        if let Some(off) = spec.as_ref().and_then(|s| s.switched_off_by(is_on)) {
            debug!(run = %run.id, feature = off, "left queued: its tool is switched off");
            continue;
        }
        // No spec: spawn_one fails the run without starting anything, so
        // it needs no slot.
        let kind = spec.map(|spec| Kind::of(spec.runner));
        if let Some(kind) = kind {
            if !slots.has_room(kind) {
                continue;
            }
        }
        match spawn_one(store, &run, notify_cfg) {
            Ok(true) => {
                if let Some(kind) = kind {
                    slots.take(kind);
                }
            }
            Ok(false) => {}
            Err(e) => warn!(run = %run.id, error = %format!("{e:#}"), "spawn pass error for run"),
        }
    }
    Ok(())
}

/// What is live right now, by kind. A running run whose spec has gone
/// counts as a model run: unknown is treated as the expensive kind.
fn live_slots(store: &Store) -> Result<Slots> {
    let mut slots = Slots::default();
    for run in store.running_runs()? {
        let kind = store
            .get_agent(&run.project, &run.agent)?
            .map_or(Kind::Model, |spec| Kind::of(spec.runner));
        slots.take(kind);
    }
    Ok(slots)
}

/// Start one pending run. `Ok(true)` when it is now running; `Ok(false)`
/// when it was left queued or finalized without starting.
fn spawn_one(store: &Store, run: &Run, notify_cfg: &crate::notify::NotifyConfig) -> Result<bool> {
    let Some(spec) = store.get_agent(&run.project, &run.agent)? else {
        return fail_run(
            store,
            run,
            &format!(
                "unknown agent {}/{}: spec no longer in store",
                run.project, run.agent
            ),
            notify_cfg,
        );
    };

    // max_concurrent: leave the run Pending (queued) while the agent is at
    // its cap; a later pass drains the queue as runs finish.
    if let Some(cap) = spec.max_concurrent {
        if store.running_count(&run.project, &run.agent)? >= cap {
            return Ok(false);
        }
    }

    let workdir = match resolve_workdir(&spec, &run.id) {
        Ok(dir) => dir,
        Err(e) => {
            return fail_run(
                store,
                run,
                &format!("worktree add failed: {e:#}"),
                notify_cfg,
            )
        }
    };

    let log_path = paths::logs_dir()?.join(format!("{}.jsonl", run.id));
    let root = chain_root(store, run);
    let purpose = job_purpose(store, &spec, &root);
    let resume = sandbox_resume(store, &spec, run);
    // The GitHub account the run's repo maps to (ghaccount.rs); a miss
    // leaves gh's own account and never fails the run.
    let signin = match paths::data_dir() {
        Ok(dirs) => crate::ghaccount::for_spawn(&spec, run, &dirs.join(&run.id), &workdir),
        Err(_) => crate::ghaccount::Signin::default(),
    };
    if let Some(line) = &signin.line {
        info!(run = %run.id, "{line}");
        store.insert_event(&run.id, "raw", Some(line))?;
    }
    let built = build_run_script(
        &spec,
        run,
        &log_path,
        &root,
        purpose.as_ref(),
        resume.as_deref(),
        signin.token.as_deref(),
    );
    let script = match built {
        Ok(script) => script,
        Err(e) => {
            let reason = format!("run setup failed: {e:#}");
            if spec.runner == Runner::Sandbox {
                // An ERROR line, so `errors` names the cause.
                store.insert_event(&run.id, "raw", Some(&format!("ERROR sandbox: {reason}")))?;
            }
            return fail_run(store, run, &reason, notify_cfg);
        }
    };
    let session = ids::tmux_session_name(&run.id);
    if let Err(e) = tmux::new_session(&session, &workdir, &script) {
        return fail_run(store, run, &format!("tmux spawn failed: {e:#}"), notify_cfg);
    }

    store.mark_running(&run.id, &session, &log_path, &workdir)?;
    store.insert_event(&run.id, "state", Some("running"))?;
    info!(run = %run.id, agent = %spec.qualified_name(), session = %session, "spawned run");
    Ok(true)
}

/// For a resumed sandbox step: the sandbox run to continue. `None` for a
/// fresh run, or one that is not a sandbox step.
fn sandbox_resume(store: &Store, spec: &AgentSpec, run: &Run) -> Option<String> {
    if spec.runner != Runner::Sandbox {
        return None;
    }
    crate::sandbox::resume_target(store, run, &paths::data_dir().ok()?)
}

/// The directory the run executes in: the declared workdir, or a fresh
/// detached git worktree of it when isolation is requested.
fn resolve_workdir(spec: &AgentSpec, run_id: &str) -> Result<PathBuf> {
    match spec.isolation {
        Isolation::None => Ok(spec.workdir.clone()),
        Isolation::Worktree => {
            let path = paths::worktrees_dir()?.join(run_id);
            // Bounded: a hung git must not wedge the daemon tick.
            let output = beagle_utils::process::output_with_timeout(
                Command::new("git")
                    .arg("-C")
                    .arg(&spec.workdir)
                    .args(["worktree", "add", "--detach"])
                    .arg(&path),
                std::time::Duration::from_secs(60),
            )
            .context("failed to execute git")?;
            if !output.status.success() {
                bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
            }
            Ok(path)
        }
    }
}

/// The complete tmux script for a run: env exports (run identity + data
/// dirs for DAG data passing), then the runner body, then the exit marker.
/// The first run in this run's chain — itself when it has no parent.
///
/// Resolved HERE, by walking the store, because it is an exact
/// identifier and the only component that can compute it correctly is
/// the one holding the lineage. The alternative was asking the model to
/// derive it from a path in its prompt, which produced a run id that
/// did not exist and a write-up that retention then swept as an orphan.
///
/// Bounded at 32: a cycle would mean a corrupt store, and hanging a
/// spawn is a worse way to find that out than stopping.
fn chain_root(store: &Store, run: &Run) -> String {
    let mut current = run.id.clone();
    let mut parent = run.parent_run_id.clone();
    for _ in 0..32 {
        let Some(id) = parent else { break };
        match store.get_run(&id) {
            Ok(Some(next)) => {
                current = next.id;
                parent = next.parent_run_id;
            }
            _ => break,
        }
    }
    current
}

/// The job this run belongs to — its chain root's agent — and that job's
/// `job-purpose.md`. Falls back to the agent's own purpose file when the
/// root is gone or undeclared.
fn job_purpose(store: &Store, spec: &AgentSpec, root: &str) -> Option<JobPurpose> {
    let root_spec = store
        .get_run(root)
        .ok()
        .flatten()
        .and_then(|r| store.get_agent(&r.project, &r.agent).ok().flatten());
    root_spec
        .filter(|s| s.purpose.is_some())
        .as_ref()
        .or(Some(spec))
        .and_then(|s| {
            s.purpose.clone().map(|path| JobPurpose {
                job: s.qualified_name(),
                path,
            })
        })
}

fn fail_run(
    store: &Store,
    run: &Run,
    reason: &str,
    notify_cfg: &crate::notify::NotifyConfig,
) -> Result<bool> {
    store.insert_event(&run.id, "note", Some(reason))?;
    store.finish_run(&run.id, RunState::Failed, None)?;
    store.insert_event(&run.id, "state", Some("failed"))?;
    info!(run = %run.id, reason = %reason, "run finished: failed (never spawned)");
    crate::notify::run_finished(None, run, RunState::Failed, notify_cfg);
    crate::push::run_finished(None, run, RunState::Failed, None);
    // Finalized, not started: it took no slot.
    Ok(false)
}

#[cfg(test)]
// Tests should fail loudly on a broken fixture; unwrapping is the clearest way.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use agent_core::types::{NotifyPolicy, Trigger};

    #[test]
    fn a_run_of_a_switched_off_tool_stays_queued() {
        let dir = std::env::temp_dir().join(format!("agentd-switch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("state.db")).unwrap();
        let spec: AgentSpec = serde_json::from_value(serde_json::json!({
            "project": "p", "name": "recap", "runner": "script",
            "command": "true", "workdir": "/tmp", "feature": "recap",
        }))
        .unwrap();
        store.reconcile_agents(&[spec]).unwrap();
        let run = store
            .create_pending_run("p", "recap", Trigger::Manual, None, None, None)
            .unwrap();
        let cfg = crate::notify::NotifyConfig {
            policy: NotifyPolicy::Off,
            icon: None,
            icon_failure: None,
            sound: String::new(),
            sound_failure: String::new(),
        };
        spawn_pending(&store, &cfg, &|tool| tool != "recap").unwrap();
        let after = store.get_run(&run.id).unwrap().unwrap();
        assert_eq!(after.state, RunState::Pending);
        assert!(after.tmux_session.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
