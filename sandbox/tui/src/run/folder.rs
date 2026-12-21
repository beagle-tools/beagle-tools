//! The run folder (`sandbox/docs/design.md`, "Run folder"): where each
//! file lives, the sandbox id, `run.toml` and `state.json`.
//!
//! ```text
//! ~/.local/state/beagle/sandbox/<id>/   (0700, never a credential;
//!                                       host-user mode: crate::host)
//!   plan.md  run.toml  state.json  checkpoint.md  checkpoints/NNN.md
//!   stop.request            `beagle sandbox stop` asks the runner to stop
//!   out/   scout/           mounted rw as /sandbox/out, /sandbox/scout
//!   net/                    squid's lists (net::podman)
//!   logs/runner.log  logs/round-NNN.jsonl  logs/hook.jsonl  logs/proxy-access.log
//! ```

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::stack::StackPr;
use crate::net::podman::run_dir;

/// The folder every run folder is in, under `home`.
pub(crate) fn sandboxes(home: &Path) -> PathBuf {
    crate::host::runs_root(home)
}

/// Where one run's files are.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    /// The run folder.
    pub root: PathBuf,
}

impl Layout {
    /// Run `id`'s folder under `home`.
    pub(crate) fn new(home: &Path, id: &str) -> Self {
        Self {
            root: run_dir(home, id),
        }
    }

    pub(crate) fn plan(&self) -> PathBuf {
        self.root.join("plan.md")
    }
    pub(crate) fn run_toml(&self) -> PathBuf {
        self.root.join("run.toml")
    }
    pub(crate) fn state(&self) -> PathBuf {
        self.root.join("state.json")
    }
    pub(crate) fn stop_request(&self) -> PathBuf {
        self.root.join("stop.request")
    }
    pub(crate) fn checkpoint(&self) -> PathBuf {
        self.root.join("checkpoint.md")
    }
    pub(crate) fn checkpoints(&self) -> PathBuf {
        self.root.join("checkpoints")
    }
    pub(crate) fn out(&self) -> PathBuf {
        self.root.join("out")
    }
    pub(crate) fn scout(&self) -> PathBuf {
        self.root.join("scout")
    }
    pub(crate) fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub(crate) fn runner_log(&self) -> PathBuf {
        self.root.join("logs/runner.log")
    }
    /// The stderr of every podman exec the runner makes.
    pub(crate) fn exec_stderr(&self) -> PathBuf {
        self.root.join("logs/exec-stderr.log")
    }
    /// Round `n`'s stream-json, `logs/round-NNN.jsonl`.
    pub(crate) fn round_log(&self, n: u32) -> PathBuf {
        self.root.join(format!("logs/round-{n:03}.jsonl"))
    }
}

/// A new sandbox id: the plan's slug, cut so the id stays a valid name
/// (40 characters at most), plus `-` and four hex characters.
pub(crate) fn new_id(slug: &str, hex4: &str) -> String {
    let mut slug: String = slug.chars().take(35).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    format!("{slug}-{hex4}")
}

/// Four random lowercase hex characters.
pub(crate) fn random_hex4() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..4].to_owned()
}

/// What a run was started with; the detached runner reads it back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RunToml {
    /// The sandbox id.
    pub id: String,
    /// The plan file it was started from (the copy is `plan.md`).
    pub plan: String,
    /// `owner/name`.
    pub repo: String,
    /// `--max-rounds`, when given: caps the plan's iterations.
    pub max_rounds: Option<u32>,
    /// 1 for a new run; a resume bumps it (task 15).
    pub attempt: u32,
    /// The agent image.
    pub image: String,
    /// `--scout-project`: the lead's project the run reports into
    /// (`run::target`); `None` mirrors into `sandbox-<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_project: Option<String>,
    /// `--scout-task`: that project's task, as its file stem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_task: Option<String>,
    /// The GitHub login the first attempt picked; every resume keeps it
    /// (unless the plan then names one with `as`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_login: Option<String>,
    /// Why it was picked: `as`, `repo`, `org`, `default` or `none`
    /// (`github::logins::Why`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_why: Option<String>,
}

impl RunToml {
    /// The login the first attempt picked, when it recorded one.
    pub(crate) fn pinned(&self) -> Option<crate::github::logins::Pick> {
        Some(crate::github::logins::Pick {
            login: self.github_login.clone()?,
            why: crate::github::logins::Why::parse(self.github_why.as_deref()?)?,
        })
    }
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    /// Bringing the machine, network and containers up, cloning.
    #[default]
    Starting,
    /// In the loop.
    Running,
    /// A stop reason is set; tearing down.
    Stopping,
    /// Finished with a stop reason.
    Stopped,
    /// Couldn't start (podman, a missing image, the clone); no stop reason.
    Failed,
}

impl Status {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }

    /// Whether the run has ended.
    pub(crate) fn ended(self) -> bool {
        matches!(self, Self::Stopped | Self::Failed)
    }
}

/// `state.json`: written after every change, read by `ls`, `stop` and
/// (task 15) `resume`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub(crate) struct State {
    pub id: String,
    pub status: Status,
    /// Rounds started.
    pub round: u32,
    /// The round cap in force.
    pub max_rounds: u32,
    /// `num_turns` summed.
    pub turns: u64,
    /// Claude Code's estimated spend, summed.
    pub cost_usd: f64,
    /// The spend cap.
    pub max_usd: f64,
    /// RFC 3339.
    pub started: String,
    /// RFC 3339, set on every write.
    pub updated: String,
    /// The design's reason name once stopped.
    pub stop_reason: Option<String>,
    /// The runner's exit code once ended.
    pub exit_code: Option<u8>,
    /// Why, for a person.
    pub detail: Option<String>,
    /// The runner's process id.
    pub pid: u32,
    /// The saved `checkpoint.md` after a stop.
    pub checkpoint: Option<String>,
    /// Who wrote it: `agent` or `runner`.
    pub checkpoint_by: Option<String>,
    /// The branch the WIP was pushed to.
    pub pushed: Option<String>,
    /// What happened to the push, for a person.
    pub push: Option<String>,
    /// The attempt: 1 for a new run; each `resume` adds one, same id.
    #[serde(default = "first_attempt")]
    pub attempt: u32,
    /// The attempt this one resumes, `None` for the first.
    #[serde(default)]
    pub parent: Option<Parent>,
    /// Seconds the earlier attempts ran: the wall clock goes on from here.
    #[serde(default)]
    pub elapsed_before: u64,
    /// The draft PRs `sbx-pr` opened, stack order, as of the last stop.
    #[serde(default)]
    pub stack: Vec<StackPr>,
    /// The plan's `model` for `claude -p`; `None` is Claude Code's default.
    #[serde(default)]
    pub model: Option<String>,
    /// The plan's `effort` for `claude -p`; `None` is Claude Code's default.
    #[serde(default)]
    pub effort: Option<String>,
    /// The lead's scout project the run reports into (`run.toml`'s);
    /// `None`: its own `sandbox-<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_project: Option<String>,
    /// That project's task, as its file stem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_task: Option<String>,
}

fn first_attempt() -> u32 {
    1
}

/// `state.json` before the first round.
pub(crate) fn initial_state(id: &str, max_rounds: u32, limits: &crate::budget::Limits) -> State {
    State {
        id: id.to_owned(),
        max_rounds,
        max_usd: limits.usd,
        started: crate::now_rfc3339(),
        pid: std::process::id(),
        attempt: 1,
        ..State::default()
    }
}

/// The attempt a resume continues from, as it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub(crate) struct Parent {
    pub attempt: u32,
    pub stop_reason: Option<String>,
    pub detail: Option<String>,
    /// The checkpoint's `branch` and `head`, when it had them.
    pub branch: Option<String>,
    pub head: Option<String>,
    /// The branch the WIP was pushed to; `None` when it wasn't.
    pub pushed: Option<String>,
    /// The unpushed commits are in `out/wip.bundle`.
    pub bundle: bool,
}

/// Creates run `layout`'s folder (0700, refusing one that exists) with
/// `out/`, `scout/`, `logs/`, `checkpoints/`, the plan and `run.toml`.
pub(crate) fn create(layout: &Layout, plan_text: &str, run: &RunToml) -> io::Result<()> {
    if let Some(parent) = layout.root.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(&layout.root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&layout.root, fs::Permissions::from_mode(0o700))?;
    }
    for dir in [
        layout.out(),
        layout.scout(),
        layout.logs(),
        layout.checkpoints(),
    ] {
        fs::create_dir_all(dir)?;
    }
    beagle_utils::fs::write_atomic(layout.plan(), plan_text.as_bytes())?;
    let text = toml::to_string(run).map_err(io::Error::other)?;
    beagle_utils::fs::write_atomic(layout.run_toml(), text.as_bytes())
}

/// Reads `run.toml`.
pub(crate) fn read_run_toml(layout: &Layout) -> Result<RunToml, String> {
    let path = layout.run_toml();
    let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes `state.json` atomically, stamping `updated`.
pub(crate) fn write_state(layout: &Layout, state: &mut State) -> io::Result<()> {
    state.updated = crate::now_rfc3339();
    let mut text = serde_json::to_string_pretty(state).map_err(io::Error::other)?;
    text.push('\n');
    beagle_utils::fs::write_atomic(layout.state(), text.as_bytes())
}

/// Reads `state.json`.
pub(crate) fn read_state(layout: &Layout) -> Result<State, String> {
    let path = layout.state();
    let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every run folder's id under `home`, sorted.
pub(crate) fn ids(home: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(sandboxes(home)) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().join("run.toml").is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .collect();
    ids.sort();
    ids
}

/// Appends lines to `logs/runner.log` (and, in the foreground, stdout).
#[derive(Debug)]
pub(crate) struct Log {
    path: PathBuf,
    echo: bool,
}

impl Log {
    pub(crate) fn new(layout: &Layout, echo: bool) -> Self {
        Self {
            path: layout.runner_log(),
            echo,
        }
    }

    /// One timestamped line. A log that can't be written is not a reason
    /// to stop a run.
    pub(crate) fn line(&self, message: &str) {
        let line = format!("{} {message}\n", crate::now_rfc3339());
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = f.write_all(line.as_bytes());
        }
        if self.echo {
            print!("{line}");
            let _ = io::stdout().flush();
        }
    }
}
