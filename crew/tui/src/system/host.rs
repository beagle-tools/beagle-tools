//! [`Host`] on this machine: Claude Code's files under `~/.claude` (or
//! `$CLAUDE_CONFIG_DIR`), `kill`, `pgrep`, and the clock.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::run;
use crate::ports::{Host, Presence};

/// The real machine.
#[derive(Debug, Clone, Default)]
pub struct RealHost;

/// Claude Code's config folder: `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
fn claude_dir() -> Option<PathBuf> {
    beagle_utils::paths::env_path("CLAUDE_CONFIG_DIR")
        .or_else(|| beagle_utils::paths::home_dir().map(|h| h.join(".claude")))
}

/// Where Claude Code keeps per-folder state (trust): `.claude.json` in
/// `$CLAUDE_CONFIG_DIR`, else in `$HOME`.
fn claude_json() -> Option<PathBuf> {
    beagle_utils::paths::env_path("CLAUDE_CONFIG_DIR")
        .or_else(beagle_utils::paths::home_dir)
        .map(|d| d.join(".claude.json"))
}

/// Whether `projects["<dir or a folder above it>"].hasTrustDialogAccepted`
/// is true in `claude_json` text. Claude Code honours trust given to a
/// parent folder.
pub fn trusted_in(claude_json: &str, real_dir: &Path) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(claude_json) else {
        return false;
    };
    let Some(projects) = v.get("projects").and_then(Value::as_object) else {
        return false;
    };
    real_dir.ancestors().any(|d| {
        projects
            .get(&d.display().to_string())
            .and_then(|p| p.get("hasTrustDialogAccepted"))
            .and_then(Value::as_bool)
            == Some(true)
    })
}

fn presence(file: &Path) -> Option<Presence> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    Some(Presence {
        pid: u32::try_from(v.get("pid")?.as_u64()?).ok()?,
        session_id: v.get("sessionId")?.as_str()?.to_owned(),
        name: v.get("name").and_then(Value::as_str).map(str::to_owned),
        cwd: v.get("cwd").and_then(Value::as_str).map(str::to_owned),
        file: file.to_path_buf(),
    })
}

const QUICK: Duration = Duration::from_secs(10);

impl Host for RealHost {
    fn presences(&self) -> Vec<Presence> {
        let Some(dir) = claude_dir().map(|d| d.join("sessions")) else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| presence(&p))
            .collect()
    }

    fn pid_alive(&self, pid: u32) -> bool {
        run(Command::new("kill").args(["-0", &pid.to_string()]), QUICK).is_ok()
    }

    fn pgrep(&self, needle: &str) -> Vec<u32> {
        run(Command::new("pgrep").args(["-f", needle]), QUICK)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    }

    fn terminate(&self, pid: u32) -> Result<(), String> {
        run(
            Command::new("kill").args(["-TERM", &pid.to_string()]),
            QUICK,
        )
        .map(drop)
    }

    fn remove_file(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    fn folder_trusted(&self, real_dir: &Path) -> bool {
        claude_json()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|text| trusted_in(&text, real_dir))
    }

    fn claude_version(&self, claude: &Path) -> Option<String> {
        let out = run(Command::new(claude).arg("--version"), QUICK).ok()?;
        out.split_whitespace()
            .find(|w| crate::config::parse_version(w).is_some())
            .map(str::to_owned)
    }

    fn new_uuid(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }

    fn now(&self) -> i64 {
        time::OffsetDateTime::now_utc().unix_timestamp()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn stop_sandbox(&self, id: &str) -> Result<(), String> {
        let beagle = beagle_utils::process::which("beagle")
            .map_or_else(|| "beagle".to_owned(), |p| p.display().to_string());
        run(
            Command::new(beagle).args(["sandbox", "stop", id]),
            Duration::from_secs(60),
        )
        .map(drop)
    }
}
