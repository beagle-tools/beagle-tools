//! [`Scout`] through `beagle scout`: crew may not link the scout crate
//! (docs/LAYOUT.md rule 4), so it reads `list --json` and runs
//! `task attach` like any other client.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::run;
use crate::ports::{Scout, ScoutProject, ScoutRow};

const CALL: Duration = Duration::from_secs(20);

/// `beagle scout`, run with the same `beagle` binary as this crew when
/// there is one (so the two always agree), else `beagle` on PATH.
#[derive(Debug, Clone)]
pub struct ScoutCli {
    beagle: PathBuf,
    env: Vec<(String, String)>,
}

impl Default for ScoutCli {
    fn default() -> Self {
        let own = std::env::current_exe().ok().filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "beagle")
        });
        let beagle = own
            .or_else(|| beagle_utils::process::which("beagle"))
            .unwrap_or_else(|| PathBuf::from("beagle"));
        Self::new(beagle)
    }
}

/// The project `slug` from `beagle scout list --json` text.
pub fn project_from_list(text: &str, slug: &str) -> Result<Option<ScoutProject>, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("beagle scout list --json: {e}"))?;
    let Some(row) = v
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r.get("id").and_then(Value::as_str) == Some(slug))
    else {
        return Ok(None);
    };
    let ids = |key: &str| -> Vec<&str> {
        row.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let open: Vec<&str> = ["working", "blocked", "waiting"]
        .into_iter()
        .flat_map(ids)
        .collect();
    Ok(Some(ScoutProject {
        status: row
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned(),
        current_task: crate::names::current_task(open).map(str::to_owned),
    }))
}

/// Every row of `beagle scout list --json` text.
pub fn rows_from_list(text: &str) -> Result<Vec<ScoutRow>, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("beagle scout list --json: {e}"))?;
    let rows = v
        .as_array()
        .ok_or("beagle scout list --json: expected an array")?;
    Ok(rows.iter().map(row).collect())
}

fn row(r: &Value) -> ScoutRow {
    let text = |key: &str| r.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let ids = |key: &str| -> Vec<String> {
        r.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let count = |key: &str| r.get(key).and_then(Value::as_u64).unwrap_or(0);
    ScoutRow {
        id: text("id"),
        title: text("title"),
        status: text("status"),
        tasks_closed: count("tasks_closed"),
        tasks_total: count("tasks_total"),
        working: ids("working"),
        waiting: ids("waiting"),
        blocked: ids("blocked"),
        dir: PathBuf::from(text("dir")),
    }
}

impl ScoutCli {
    /// `beagle scout` through the `beagle` binary at `beagle`.
    pub fn new(beagle: PathBuf) -> Self {
        Self {
            beagle,
            env: Vec::new(),
        }
    }

    /// Also sets `name=value` for every call (a test's own store:
    /// `BEAGLE_SCOUT_ROOT`).
    #[must_use]
    pub fn with_env(mut self, name: &str, value: &str) -> Self {
        self.env.push((name.to_owned(), value.to_owned()));
        self
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.beagle);
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }

    fn list_text(&self) -> Result<String, String> {
        run(self.command().args(["scout", "list", "--json"]), CALL)
    }
}

impl Scout for ScoutCli {
    fn project(&self, slug: &str) -> Result<Option<ScoutProject>, String> {
        project_from_list(&self.list_text()?, slug)
    }

    fn list(&self) -> Result<Vec<ScoutRow>, String> {
        rows_from_list(&self.list_text()?)
    }

    fn attach(&self, project: &str, task: &str, session_id: &str) -> Result<(), String> {
        let mut cmd = self.command();
        cmd.args([
            "scout",
            "task",
            "attach",
            project,
            task,
            "--session",
            session_id,
        ]);
        run(&mut cmd, CALL).map(drop)
    }

    fn block(&self, project: &str, task: &str, question: &str) -> Result<(), String> {
        if project.starts_with('-') || task.starts_with('-') {
            return Err(format!(
                "not a scout project and task: {project:?} {task:?}"
            ));
        }
        let mut cmd = self.command();
        cmd.args([
            "scout", "task", "block", project, task, "--reason", question,
        ]);
        run(&mut cmd, CALL).map(drop)
    }
}
