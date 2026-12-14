//! `runner: sandbox`: a step that runs as one `beagle sandbox` run instead
//! of `claude -p` on this Mac.
//!
//! The lifecycle stays agentd's: the run is a tmux session like any other,
//! so `top`, `logs`, `kill`, timeouts and caps work unchanged. What differs:
//!
//! - **Spawn** ([`body`]): agentd renders the manifest's `plan:` into
//!   `<data dir>/plan.md` ([`plan`]) and the session runs
//!   `beagle sandbox run <plan>` in the foreground, its output in the log.
//!   A resumed step (`beagle agent resume`) whose earlier run reached the
//!   sandbox runs `beagle sandbox resume <id> --plan <plan>` instead, so
//!   the sandbox picks up from its checkpoint and branch.
//! - **Link** ([`link_from_line`]): the sandbox's first line,
//!   `sandbox <id>: <run folder>`, makes `<data dir>/sandbox-run` (the id)
//!   and `<data dir>/sandbox` (a link to the run folder) as the log is
//!   ingested, so even a killed or timed-out run can be resumed.
//! - **Finish** ([`finish`]): the exit code becomes the run state and the
//!   stop reason an `ERROR` line; on `done` the manifest's `triggers` are
//!   queued, since the box has no `beagle` to start them itself.

pub(crate) mod finish;
pub(crate) mod plan;

use std::path::{Path, PathBuf};

use agent_core::resume::RESUMED_FROM;
use agent_core::state::Store;
use agent_core::types::{AgentSpec, Run};
use beagle_utils::shell::quote as shell_quote;

/// The file in a run's data dir holding its sandbox run id.
pub(crate) const RUN_FILE: &str = "sandbox-run";
/// The link in a run's data dir to its sandbox run folder.
pub(crate) const LINK: &str = "sandbox";
/// How `beagle sandbox run` announces the run, on its first line.
const STARTED: &str = "sandbox ";

/// The `beagle` to call: the daemon's own install when it runs as
/// `<beagle> agent` (`$AGENTD_CTL`), else `beagle` from PATH.
pub(crate) fn beagle_command(ctl: &str) -> String {
    match ctl.strip_suffix(" agent") {
        Some(exe) if !exe.is_empty() => exe.to_owned(),
        _ => "beagle".to_owned(),
    }
}

/// The run script's body for a sandbox step: the plan already written to
/// `plan`, then `run` (or `resume <id>`), logged with the exit marker.
pub(crate) fn body(beagle: &str, plan: &Path, log: &Path, resume: Option<&str>) -> String {
    let plan = shell_quote(&plan.to_string_lossy());
    let log = shell_quote(&log.to_string_lossy());
    let beagle = shell_quote(beagle);
    let call = match resume {
        Some(id) => format!("{beagle} sandbox resume {} --plan {plan}", shell_quote(id)),
        None => format!("{beagle} sandbox run {plan}"),
    };
    format!("{call} >> {log} 2>&1; printf \"__AGENTD_EXIT__:%s\\n\" \"$?\" >> {log}")
}

/// The sandbox run a resumed run continues: the run it was resumed from
/// (its first `resumed from <id>` note), if that run reached the sandbox.
/// Carries that run's link into this run's data dir on the way, so the
/// resumed run is linked before its first line and can be resumed again,
/// and the sandbox's spend so far, so this run records only its own.
pub(crate) fn resume_target(store: &Store, run: &Run, data_root: &Path) -> Option<String> {
    let events = store.events_after(&run.id, 0, 20).ok()?;
    let from = events.iter().find_map(|e| {
        (e.kind == "note")
            .then_some(e.payload.as_deref())
            .flatten()
            .and_then(|p| p.strip_prefix(RESUMED_FROM))
    })?;
    let from = data_root.join(from);
    let id = linked_id(&from)?;
    let to = data_root.join(&run.id);
    carry_link(&from, &to);
    finish::Baseline::save(&to);
    Some(id)
}

/// The sandbox run id recorded in `data_dir`, if any.
pub(crate) fn linked_id(data_dir: &Path) -> Option<String> {
    let id = std::fs::read_to_string(data_dir.join(RUN_FILE)).ok()?;
    let id = id.trim();
    is_id(id).then(|| id.to_owned())
}

/// A sandbox run id: `<slug>-<4 hex>`, lowercase letters, digits, dashes.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The `(id, run folder)` announced by a `sandbox <id>: <folder>` line.
pub(crate) fn started_line(line: &str) -> Option<(&str, &Path)> {
    let rest = line.trim_end().strip_prefix(STARTED)?;
    let (id, folder) = rest.split_once(": ")?;
    let folder = Path::new(folder.trim());
    (is_id(id) && folder.is_absolute()).then_some((id, folder))
}

/// Records `id` and links its run folder into `data_dir`. Idempotent: a
/// second call for the same id changes nothing.
pub(crate) fn link(data_dir: &Path, id: &str, folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    if linked_id(data_dir).as_deref() == Some(id) && data_dir.join(LINK).exists() {
        return Ok(());
    }
    std::fs::write(data_dir.join(RUN_FILE), format!("{id}\n"))?;
    let link = data_dir.join(LINK);
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(folder, link)
}

/// Links the run when `line` is the sandbox's start line. Returns whether
/// it was one.
pub(crate) fn link_from_line(data_dir: &Path, line: &str) -> bool {
    let Some((id, folder)) = started_line(line) else {
        return false;
    };
    if let Err(e) = link(data_dir, id, folder) {
        tracing::warn!(error = %e, dir = %data_dir.display(), "link sandbox run");
    }
    true
}

/// Copies an earlier run's link into another run's data dir.
fn carry_link(from: &Path, to: &Path) {
    let Some(id) = linked_id(from) else { return };
    let folder: PathBuf = match std::fs::read_link(from.join(LINK)) {
        Ok(folder) => folder,
        Err(_) => return,
    };
    let _ = link(to, &id, &folder);
}

/// Writes the plan for `run` to `<data dir>/plan.md` and returns its path.
pub(crate) fn write_plan(
    spec: &AgentSpec,
    run: &Run,
    data_dir: &Path,
    prompt: Option<String>,
) -> anyhow::Result<PathBuf> {
    let parent = run
        .parent_run_id
        .as_ref()
        .and_then(|p| data_dir.parent().map(|root| root.join(p)));
    let sources = plan::Sources {
        model: run.model.as_deref().or(spec.model.as_deref()),
        prompt,
        parent_dir: parent.as_deref(),
        now: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    };
    let text = plan::render(spec, run, &sources).map_err(anyhow::Error::msg)?;
    let path = data_dir.join("plan.md");
    std::fs::write(&path, text)?;
    Ok(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "../tests/sandbox.rs"]
mod tests;
