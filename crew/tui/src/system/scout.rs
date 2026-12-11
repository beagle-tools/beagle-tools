//! [`Scout`] through `beagle scout`: crew may not link the scout crate
//! (docs/LAYOUT.md rule 4), so it reads `list --json` and runs
//! `task attach` like any other client.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::run;
use crate::ports::{Scout, ScoutProject};

const CALL: Duration = Duration::from_secs(20);

/// `beagle scout`, run with the same `beagle` binary as this crew when
/// there is one (so the two always agree), else `beagle` on PATH.
#[derive(Debug, Clone)]
pub struct ScoutCli {
    beagle: PathBuf,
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
        Self { beagle }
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

impl Scout for ScoutCli {
    fn project(&self, slug: &str) -> Result<Option<ScoutProject>, String> {
        let text = run(
            Command::new(&self.beagle).args(["scout", "list", "--json"]),
            CALL,
        )?;
        project_from_list(&text, slug)
    }

    fn attach(&self, project: &str, task: &str, session_id: &str) -> Result<(), String> {
        let mut cmd = Command::new(&self.beagle);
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
}
