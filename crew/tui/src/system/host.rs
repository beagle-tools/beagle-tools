//! [`Host`] on this machine: Claude Code's files under `~/.claude` (or
//! `$CLAUDE_CONFIG_DIR`), `kill`, `pgrep`, and the clock.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::Value;

use super::run;
use crate::ports::{GhRun, Host, Presence, SandboxRun, SandboxStarted};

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
/// parent folder, but not past the git repository `real_dir` is in: inside
/// `repo_root` it still shows the dialog when only a folder above the repo
/// is trusted (checked live with Claude Code 2.1.306), so the walk stops
/// there.
pub fn trusted_in(claude_json: &str, real_dir: &Path, repo_root: Option<&Path>) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(claude_json) else {
        return false;
    };
    let Some(projects) = v.get("projects").and_then(Value::as_object) else {
        return false;
    };
    let mut seen_root = false;
    real_dir.ancestors().any(|d| {
        if seen_root {
            return false;
        }
        seen_root = repo_root == Some(d);
        projects
            .get(&d.display().to_string())
            .and_then(|p| p.get("hasTrustDialogAccepted"))
            .and_then(Value::as_bool)
            == Some(true)
    })
}

/// Whether Claude Code trusts `real_dir` by `claude_json`: the folder or
/// one above it within its git repository ([`trusted_in`]), or, in a linked
/// worktree, its main checkout ([`main_worktree`]).
pub fn folder_trusted_in(claude_json: &str, real_dir: &Path) -> bool {
    let root = repo_root(real_dir);
    trusted_in(claude_json, real_dir, root)
        || root
            .and_then(main_worktree)
            .is_some_and(|main| trusted_in(claude_json, &main, Some(&main)))
}

/// The git repository `dir` is in: the nearest folder holding `.git`.
fn repo_root(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|d| d.join(".git").exists())
}

/// The main checkout of the linked `git worktree` at `repo_root`, when it
/// is one: Claude Code keys a worktree's trust by its main repository (a
/// worktree of a trusted checkout shows no prompt and gets no entry of
/// its own). Read from the files git keeps, never by running git: the
/// worktree's `.git` file names its git dir, whose `commondir` is the main
/// `.git`. A submodule (no `commondir`) or a bare repository is `None`.
pub fn main_worktree(repo_root: &Path) -> Option<PathBuf> {
    let dot_git = std::fs::read_to_string(repo_root.join(".git")).ok()?;
    let gitdir = repo_root.join(dot_git.trim().strip_prefix("gitdir:")?.trim());
    let common = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let common = std::fs::canonicalize(gitdir.join(common.trim())).ok()?;
    if common.file_name()? != ".git" {
        return None;
    }
    common.parent().map(Path::to_path_buf)
}

/// `sbx-…`-style ids: ASCII letters, digits, `-` and `_`, not starting with
/// `-`, at most 64 characters.
pub fn valid_sandbox_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The parent chain of `pid` in `ps -A -o pid=,ppid=` output, nearest
/// first, without `pid` itself; stops at pid 1 or a loop.
pub fn ancestors_in(ps: &str, pid: u32) -> Vec<u32> {
    let parents: std::collections::HashMap<u32, u32> = ps
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect();
    let mut out = Vec::new();
    let mut at = pid;
    while let Some(&parent) = parents.get(&at) {
        if parent <= 1 || parent == at || out.contains(&parent) || out.len() >= 256 {
            break;
        }
        out.push(parent);
        at = parent;
    }
    out
}

fn presence(file: &Path) -> Option<Presence> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    Some(Presence {
        pid: u32::try_from(v.get("pid")?.as_u64()?).ok()?,
        session_id: v.get("sessionId")?.as_str()?.to_owned(),
        name: v.get("name").and_then(Value::as_str).map(str::to_owned),
        cwd: v.get("cwd").and_then(Value::as_str).map(str::to_owned),
        file: file.to_path_buf(),
        idle_since: (v.get("status").and_then(Value::as_str) == Some("idle"))
            .then(|| v.get("statusUpdatedAt")?.as_i64().map(|ms| ms / 1000))
            .flatten(),
    })
}

/// How much of the end of `history.jsonl` [`Host::last_prompt`] reads: a
/// lead that just ended typed its last prompt recently.
const HISTORY_TAIL: u64 = 1 << 20;

/// The last `max` bytes of `file`, from the first whole line.
fn read_tail(file: &Path, max: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(file).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(if start == 0 {
        text
    } else {
        text.split_once('\n')
            .map(|(_, rest)| rest.to_owned())
            .unwrap_or_default()
    })
}

/// The newest `history.jsonl` line of `session_id`: its `display` text
/// and `timestamp` (milliseconds) in seconds.
pub fn last_prompt_in(text: &str, session_id: &str) -> Option<(String, i64)> {
    text.lines().rev().find_map(|line| {
        if !line.contains(session_id) {
            return None;
        }
        let v: Value = serde_json::from_str(line).ok()?;
        if v.get("sessionId")?.as_str()? != session_id {
            return None;
        }
        let display = v.get("display")?.as_str()?.to_owned();
        let at = v.get("timestamp").and_then(Value::as_i64).unwrap_or(0) / 1000;
        Some((display, at))
    })
}

const QUICK: Duration = Duration::from_secs(10);

/// Ctrl-C, SIGTERM and SIGHUP while crew waits on the user: `hit` records
/// one; `usual` (true outside a wait) lets the signal act as it always
/// does (end the process). Registered once, on the first wait.
struct Interrupts {
    hit: Arc<AtomicBool>,
    usual: Arc<AtomicBool>,
}

fn interrupts() -> Option<&'static Interrupts> {
    static CELL: OnceLock<Option<Interrupts>> = OnceLock::new();
    CELL.get_or_init(|| {
        let i = Interrupts {
            hit: Arc::new(AtomicBool::new(false)),
            usual: Arc::new(AtomicBool::new(true)),
        };
        for sig in [
            signal_hook::consts::SIGINT,
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGHUP,
        ] {
            signal_hook::flag::register_conditional_default(sig, Arc::clone(&i.usual)).ok()?;
            signal_hook::flag::register(sig, Arc::clone(&i.hit)).ok()?;
        }
        Some(i)
    })
    .as_ref()
}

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

    fn last_prompt(&self, session_id: &str) -> Option<(String, i64)> {
        let file = claude_dir()?.join("history.jsonl");
        last_prompt_in(&read_tail(&file, HISTORY_TAIL)?, session_id)
    }

    fn transcript_exists(&self, session_id: &str) -> bool {
        let Some(projects) = claude_dir().map(|d| d.join("projects")) else {
            return false;
        };
        let file = format!("{session_id}.jsonl");
        std::fs::read_dir(projects).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|e| e.path().join(&file).is_file())
        })
    }

    fn user_turn(&self, session_id: &str, prompt_id: &str) -> Option<String> {
        crate::relay::transcript::user_turn(&claude_dir()?, session_id, prompt_id)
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

    fn command_line(&self, pid: u32) -> Option<String> {
        let out = run(
            Command::new("ps").args(["-o", "command=", "-p", &pid.to_string()]),
            QUICK,
        )
        .ok()?;
        let line = out.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }

    fn ancestors(&self) -> Vec<u32> {
        let table =
            run(Command::new("ps").args(["-A", "-o", "pid=,ppid="]), QUICK).unwrap_or_default();
        ancestors_in(&table, std::process::id())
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
            .is_some_and(|text| folder_trusted_in(&text, real_dir))
    }

    fn beagle_bin(&self) -> Option<PathBuf> {
        super::own_beagle()
    }

    fn notify(&self, line: &str) {
        eprintln!("{line}");
    }

    fn catch_interrupts(&self, on: bool) {
        if let Some(i) = interrupts() {
            if on {
                i.hit.store(false, Ordering::SeqCst);
            }
            i.usual.store(!on, Ordering::SeqCst);
        }
    }

    fn interrupted(&self) -> bool {
        interrupts().is_some_and(|i| i.hit.load(Ordering::SeqCst))
    }

    fn on_terminal(&self) -> bool {
        super::terminal::on_terminal()
    }

    fn spawn_foreground(&self, argv: &[String], cwd: &Path) -> Result<(), String> {
        super::terminal::spawn(argv, cwd)
    }

    fn foreground_running(&self) -> bool {
        super::terminal::running()
    }

    fn end_foreground(&self, grace: Duration) {
        super::terminal::end(grace);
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
        // The id comes from a lead record, which is a file: never let it be
        // read as a flag or carry anything but an id's characters.
        if !valid_sandbox_id(id) {
            return Err(format!("not a sandbox id: {id:?}"));
        }
        run(
            Command::new(super::beagle_program()).args(["sandbox", "stop", id]),
            Duration::from_secs(60),
        )
        .map(drop)
    }

    fn sandbox_plan_check(&self, plan: &Path) -> Result<(), String> {
        super::sandbox::plan_check(plan)
    }

    fn sandbox_run(
        &self,
        plan: &Path,
        project: &str,
        task: &str,
    ) -> Result<SandboxStarted, String> {
        super::sandbox::start(plan, project, task)
    }

    fn sandbox_resume(&self, id: &str, plan: Option<&Path>) -> Result<(), String> {
        super::sandbox::resume(id, plan)
    }

    fn sandbox_state(&self, run_dir: &Path) -> Option<SandboxRun> {
        super::sandbox::state(run_dir)
    }

    fn gh_logins(&self) -> Result<Vec<String>, String> {
        super::gh::logins()
    }

    fn gh_user_id(&self, login: &str) -> Result<u64, String> {
        super::gh::user_id(login)
    }

    fn gh_path(&self) -> Option<PathBuf> {
        super::gh::path()
    }

    fn run_gh(&self, argv: &[String], capture: bool) -> Result<GhRun, String> {
        super::gh::run(argv, capture)
    }
}
