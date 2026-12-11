//! `beagle sandbox` for sandboxed workers: plan check, run, resume, and
//! reading a run's `state.json`. Every id is checked before it reaches a
//! command line, and every path is passed as one argument.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::{run, valid_sandbox_id};
use crate::ports::{SandboxRun, SandboxStarted};

/// `run --detach` and `resume --detach` check the plan, the credentials
/// and podman before handing over to tmux.
const START: Duration = Duration::from_secs(120);
const CHECK: Duration = Duration::from_secs(30);

/// The largest `state.json` crew reads.
const MAX_STATE: u64 = 1 << 20;

fn beagle() -> Command {
    let beagle = beagle_utils::process::which("beagle")
        .map_or_else(|| "beagle".to_owned(), |p| p.display().to_string());
    Command::new(beagle)
}

/// `beagle sandbox plan check <plan>`.
pub(super) fn plan_check(plan: &Path) -> Result<(), String> {
    let mut cmd = beagle();
    cmd.args(["sandbox", "plan", "check"]).arg(plan);
    run(&mut cmd, CHECK).map(drop)
}

/// `beagle sandbox run <plan> --detach --scout-project P --scout-task T`.
pub(super) fn start(plan: &Path, project: &str, task: &str) -> Result<SandboxStarted, String> {
    if project.starts_with('-') || task.starts_with('-') {
        return Err(format!(
            "not a scout project and task: {project:?} {task:?}"
        ));
    }
    let mut cmd = beagle();
    cmd.args(["sandbox", "run"]).arg(plan).args([
        "--detach",
        "--scout-project",
        project,
        "--scout-task",
        task,
    ]);
    let out = run(&mut cmd, START)?;
    started_from_output(&out).ok_or_else(|| {
        format!(
            "`beagle sandbox run` started, but its output names no sandbox: {}",
            crate::names::clean(&out, 200)
        )
    })
}

/// `beagle sandbox resume <id> --detach [--plan P]`.
pub(super) fn resume(id: &str, plan: Option<&Path>) -> Result<(), String> {
    if !valid_sandbox_id(id) {
        return Err(format!("not a sandbox id: {id:?}"));
    }
    let mut cmd = beagle();
    cmd.args(["sandbox", "resume", id, "--detach"]);
    if let Some(plan) = plan {
        cmd.arg("--plan").arg(plan);
    }
    run(&mut cmd, START).map(drop)
}

/// The run `beagle sandbox run` prints first: `sandbox <id>: <run folder>`.
pub fn started_from_output(out: &str) -> Option<SandboxStarted> {
    out.lines().find_map(|line| {
        let (id, dir) = line.strip_prefix("sandbox ")?.split_once(": ")?;
        let dir = dir.trim();
        (valid_sandbox_id(id) && dir.starts_with('/')).then(|| SandboxStarted {
            id: id.to_owned(),
            run_dir: dir.into(),
        })
    })
}

/// `<run_dir>/state.json`, when readable.
pub(super) fn state(run_dir: &Path) -> Option<SandboxRun> {
    let file = run_dir.join("state.json");
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_STATE {
        return None;
    }
    run_from_state_json(&std::fs::read_to_string(file).ok()?)
}

/// The fields crew uses from a `state.json` text.
pub fn run_from_state_json(text: &str) -> Option<SandboxRun> {
    let v: Value = serde_json::from_str(text).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    Some(SandboxRun {
        status: s("status")?,
        attempt: v
            .get("attempt")
            .and_then(Value::as_u64)
            .and_then(|a| u32::try_from(a).ok())
            .unwrap_or(1),
        stop_reason: s("stop_reason"),
        detail: s("detail"),
        checkpoint: s("checkpoint"),
        prs: v
            .get("stack")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|p| p.get("url").and_then(Value::as_str))
            .filter(|u| u.starts_with("https://"))
            .map(str::to_owned)
            .collect(),
        pid: v
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
            .unwrap_or(0),
    })
}
