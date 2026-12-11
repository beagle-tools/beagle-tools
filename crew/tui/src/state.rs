//! Crew's own files (`crew/docs/design.md`, "State on disk"):
//! `~/.local/state/beagle/crew/` (mode 0700), or `$BEAGLE_CREW_STATE`.
//!
//! ```text
//! manager.json             the manager's record (a LeadRecord named crew-manager)
//! leads/<project>.json     one live or recent lead (LeadRecord), a cache:
//!                          every command re-checks the live signals
//! leads/<project>.ready    the lead's "handoff written" mark (beagle crew ready)
//! leads/retired/<p>-<date>.json  a retired lead's last record
//! locks/watch.lock         flock, held by the one running watcher
//! watch.json               the watcher's pid and heartbeat
//! watch-cursor.json        where the watcher got to in the event spools
//! logs/watch.{out,err}.log the launchd agent's output
//! locks/<project>.lock     flock, held during start, resume, stop
//! locks/leads.lock         flock, held while counting leads for max_leads
//! STOP                     kill-switch latch: no start or resume while it exists
//! audit.jsonl              every crew action, one JSON line each (crate::audit)
//! locks/audit.lock         flock, held while appending to or rotating it
//! prompts/lead-<sha>.md    the role prompt a session started with
//! githooks/<hook>          the push guard leads' git runs (core.hooksPath)
//! ```

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The env var that moves the state folder (tests, drills).
pub const STATE_ENV: &str = "BEAGLE_CREW_STATE";

/// How many times [`StateDir::try_lock`] tries before it says "held".
const TRY_LOCK_TRIES: u32 = 8;

/// The state folder.
#[derive(Debug, Clone)]
pub struct StateDir {
    root: PathBuf,
}

/// A held flock; released when dropped (or when the process dies).
#[derive(Debug)]
pub struct Lock(#[allow(dead_code)] File);

impl StateDir {
    /// `$BEAGLE_CREW_STATE`, else `$XDG_STATE_HOME/beagle/crew`.
    pub fn default_root() -> Option<PathBuf> {
        beagle_utils::paths::env_path(STATE_ENV).or_else(|| {
            beagle_utils::paths::xdg_state_home().map(|d| d.join("beagle").join("crew"))
        })
    }

    /// The state folder at `root` (created on first write).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder itself.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/<sub>`, created with mode 0700.
    pub fn dir(&self, sub: &str) -> io::Result<PathBuf> {
        let dir = if sub.is_empty() {
            self.root.clone()
        } else {
            self.root.join(sub)
        };
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        Ok(dir)
    }

    /// Whether the `STOP` latch is set.
    pub fn stop_latched(&self) -> bool {
        self.stop_file().exists()
    }

    /// `<root>/STOP`.
    pub fn stop_file(&self) -> PathBuf {
        self.root.join("STOP")
    }

    /// Sets the `STOP` latch (when and by whom, as text). `Ok(false)` when
    /// it was already set: the first setter's note stays.
    pub fn set_stop(&self, now: i64, by: &str) -> Result<bool, String> {
        if self.stop_latched() {
            return Ok(false);
        }
        self.dir("").map_err(|e| format!("state folder: {e}"))?;
        let path = self.stop_file();
        let text = format!(
            "set {} by {by}: nothing starts or resumes; `beagle crew unstop` clears it\n",
            rfc3339(now)
        );
        beagle_utils::fs::write_atomic_with_mode(&path, text.as_bytes(), 0o600)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(true)
    }

    /// Removes the `STOP` latch; `Ok(false)` when it wasn't set.
    pub fn clear_stop(&self) -> Result<bool, String> {
        let path = self.stop_file();
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Takes `locks/<name>.lock`, waiting for any other holder.
    pub fn lock(&self, name: &str) -> io::Result<Lock> {
        let path = self.dir("locks")?.join(format!("{name}.lock"));
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.lock()?;
        Ok(Lock(file))
    }

    /// Takes `locks/<name>.lock` if nobody holds it; `Ok(None)` when
    /// another process does.
    pub fn try_lock(&self, name: &str) -> io::Result<Option<Lock>> {
        let path = self.dir("locks")?.join(format!("{name}.lock"));
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path)?;
        // A few quick retries: a child process this one is starting holds a
        // copy of every open file until its exec, released lock included.
        for _ in 0..TRY_LOCK_TRIES {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Lock(file))),
                Err(std::fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(None)
    }

    /// `leads/<project>.json`.
    pub fn lead_file(&self, project: &str) -> PathBuf {
        self.root.join("leads").join(format!("{project}.json"))
    }

    /// The recorded lead of `project`, if any.
    pub fn read_lead(&self, project: &str) -> Result<Option<LeadRecord>, String> {
        read_record(&self.lead_file(project))
    }

    /// Writes `record` atomically (mode 0600).
    pub fn write_lead(&self, record: &LeadRecord) -> Result<(), String> {
        let dir = self
            .dir("leads")
            .map_err(|e| format!("state folder: {e}"))?;
        write_record(&dir.join(format!("{}.json", record.project)), record)
    }

    /// `manager.json`.
    pub fn manager_file(&self) -> PathBuf {
        self.root.join("manager.json")
    }

    /// The manager's record, if any.
    pub fn read_manager(&self) -> Result<Option<LeadRecord>, String> {
        read_record(&self.manager_file())
    }

    /// Writes the manager's record atomically (mode 0600).
    pub fn write_manager(&self, record: &LeadRecord) -> Result<(), String> {
        self.dir("").map_err(|e| format!("state folder: {e}"))?;
        write_record(&self.manager_file(), record)
    }

    /// Every recorded lead's project slug.
    pub fn lead_projects(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.root.join("leads")) else {
            return Vec::new();
        };
        let mut out: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                name.strip_suffix(".json").map(str::to_owned)
            })
            .collect();
        out.sort();
        out
    }

    /// `leads/<project>.ready`: written by `beagle crew ready`.
    pub fn ready_file(&self, project: &str) -> PathBuf {
        self.root.join("leads").join(format!("{project}.ready"))
    }

    /// When the lead last said its handoff is written (Unix seconds).
    pub fn ready_at(&self, project: &str) -> Option<i64> {
        std::fs::read_to_string(self.ready_file(project))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    /// Marks `project`'s handoff as written at `now`.
    pub fn mark_ready(&self, project: &str, now: i64) -> Result<(), String> {
        self.dir("leads")
            .map_err(|e| format!("state folder: {e}"))?;
        let path = self.ready_file(project);
        beagle_utils::fs::write_atomic_with_mode(&path, format!("{now}\n").as_bytes(), 0o600)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

impl StateDir {
    /// Moves `record` (state `retired`) to `leads/retired/<project>-<date>.json`
    /// (`-2`, `-3`… when that exists) and removes the live record and its
    /// ready mark. Returns the new file.
    pub fn retire_lead(&self, record: &LeadRecord, now: i64) -> Result<PathBuf, String> {
        let dir = self
            .dir("leads/retired")
            .map_err(|e| format!("state folder: {e}"))?;
        let date: String = rfc3339(now).chars().take(10).collect();
        let base = format!("{}-{date}", record.project);
        let path = (1..1000_u32)
            .map(|n| match n {
                1 => dir.join(format!("{base}.json")),
                n => dir.join(format!("{base}-{n}.json")),
            })
            .find(|p| !p.exists())
            .unwrap_or_else(|| dir.join(format!("{base}.json")));
        let mut text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
        text.push('\n');
        beagle_utils::fs::write_atomic_with_mode(&path, text.as_bytes(), 0o600)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for gone in [
            self.lead_file(&record.project),
            self.ready_file(&record.project),
        ] {
            match std::fs::remove_file(&gone) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", gone.display()))
                }
                _ => {}
            }
        }
        Ok(path)
    }

    /// Writes `watch.json`: the watcher's pid and heartbeat.
    pub fn write_heartbeat(&self, pid: u32, now: i64, started: i64) -> Result<(), String> {
        let dir = self.dir("").map_err(|e| format!("state folder: {e}"))?;
        let path = dir.join("watch.json");
        let text = serde_json::json!({
            "v": 1,
            "pid": pid,
            "started_at": rfc3339(started),
            "heartbeat": rfc3339(now),
            "heartbeat_unix": now,
        });
        beagle_utils::fs::write_atomic_with_mode(&path, format!("{text:#}\n").as_bytes(), 0o600)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// `state` in a lead record. A cache of the last thing crew saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadState {
    /// Window opened, waiting for Claude to come up.
    Starting,
    /// Running.
    Alive,
    /// Its process ended without `stop`.
    Dead,
    /// `stop` is running.
    Stopping,
    /// Stopped by `stop`; `lead` resumes it.
    Stopped,
    /// Its project closed; writing its lessons (task 08).
    Retiring,
    /// Gone for good (task 08).
    Retired,
}

/// The `claude` a lead runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeBin {
    /// Absolute path.
    pub path: PathBuf,
    /// `claude --version`, when it answered.
    pub version: Option<String>,
}

/// Where a lead lives in Rex.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RexIds {
    /// The crew session's id.
    pub session_id: String,
    /// The lead's window.
    pub window_id: String,
    /// The window's first block, running claude.
    pub block_id: String,
}

/// One restart of a lead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    /// RFC 3339 time.
    pub at: String,
    /// Unix seconds (for the daily cap).
    pub at_unix: i64,
    /// The exit code that preceded it, when known.
    pub exit_code: Option<i32>,
    /// `user`, `manager`, `lead`, `watcher`.
    pub by: String,
}

/// `leads/<project>.json` (design "State on disk"). Keys this version
/// doesn't know (later tasks' `workers`, `retire`) are kept as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeadRecord {
    /// Format version (1).
    pub v: u32,
    /// The scout project slug.
    pub project: String,
    /// The last state crew saw.
    pub state: LeadState,
    /// The Claude session id.
    pub session_id: String,
    /// Earlier session ids (`lead --fresh`), oldest first.
    #[serde(default)]
    pub previous_sessions: Vec<String>,
    /// `lead-<project>`.
    pub name: String,
    /// The real path of the folder it runs in.
    pub dir: PathBuf,
    /// The `claude` binary.
    pub claude: ClaudeBin,
    /// `--model` at the last start or resume.
    pub model: String,
    /// `--effort` at the last start or resume.
    pub effort: Option<String>,
    /// The role prompt file the session started with.
    pub role_prompt_file: PathBuf,
    /// Its sha256.
    pub role_prompt_sha256: String,
    /// Where it lives in Rex.
    pub rex: RexIds,
    /// Claude's pid, once it came up.
    pub pid: Option<u32>,
    /// The window label crew last set.
    pub window_label: String,
    /// RFC 3339 time of the first start.
    pub started_at: String,
    /// Every resume.
    #[serde(default)]
    pub restarts: Vec<Restart>,
    /// Keys from later versions, kept untouched.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

fn read_record(path: &Path) -> Result<Option<LeadRecord>, String> {
    match beagle_utils::fs::read_optional(path) {
        Ok(None) => Ok(None),
        Ok(Some(text)) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_record(path: &Path, record: &LeadRecord) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    text.push('\n');
    beagle_utils::fs::write_atomic_with_mode(path, text.as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Unix seconds as RFC 3339 UTC (`2026-12-11T15:30:00Z`).
pub fn rfc3339(unix: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_else(|| unix.to_string())
}
