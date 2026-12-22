//! What crew drives, behind traits so tests use fakes: Rex (windows,
//! blocks, keys, screens), the host (Claude's presence files, processes,
//! folder trust, ids, the clock) and scout (projects, session attach).
//! The real versions live in `system/`; the fakes in `fakes/`
//! (tests, and other crates' tests through the `fakes` feature).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::relay::transcript::Turn;

/// A window to open in a Rex session, with its program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSpec {
    /// The Rex session id.
    pub session: String,
    /// The window label.
    pub label: String,
    /// The folder the program starts in.
    pub cwd: PathBuf,
    /// `NAME=VALUE` pairs set for the program.
    pub env: Vec<(String, String)>,
    /// The program (absolute) and its arguments.
    pub argv: Vec<String>,
}

/// A window Rex created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    /// Its id.
    pub window_id: String,
    /// Its first block: the program's pane.
    pub block_id: String,
}

/// How a block's program ended, from `rex wait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Still running when the wait gave up.
    Running,
    /// Gone; the exit code when Rex still knew it.
    Exited(Option<i32>),
}

/// The Rex CLI. Every call names the session: block ids alone don't reach
/// another session's blocks.
pub trait Rex {
    /// The id of the session labelled `label`, if any.
    fn find_session(&self, label: &str) -> Result<Option<String>, String>;
    /// Creates a session labelled `label` whose first window runs `spec`
    /// (`spec.session` is ignored); returns the session's id and the window.
    fn new_session_with(&self, label: &str, spec: &WindowSpec)
        -> Result<(String, Created), String>;
    /// Opens a window running `spec.argv` without focusing it.
    fn new_window(&self, spec: &WindowSpec) -> Result<Created, String>;
    /// The pid of the program in `block`, or `None` when the block is gone.
    fn block_pid(&self, session: &str, block: &str) -> Result<Option<u32>, String>;
    /// Types `text` into `block` (no Enter).
    fn send_text(&self, session: &str, block: &str, text: &str) -> Result<(), String>;
    /// Presses `key` (`enter`, `ctrl+u`) in `block`.
    fn send_key(&self, session: &str, block: &str, key: &str) -> Result<(), String>;
    /// Waits up to `timeout` for `block`'s program to end.
    fn wait_exit(&self, session: &str, block: &str, timeout: Duration) -> Result<Exit, String>;
    /// `block`'s screen as text.
    fn capture(&self, session: &str, block: &str) -> Result<String, String>;
    /// `block`'s screen with its control sequences (`--format=vt`): what
    /// was drawn dim, in inverse or in colour, which text drops.
    fn capture_vt(&self, session: &str, block: &str) -> Result<String, String>;
    /// Makes `window` the session's active window.
    fn focus_window(&self, session: &str, window: &str) -> Result<(), String>;
    /// Switches the Rex app's view to `window` in `session` (the app
    /// client's `session.select` action). Fails when no Rex app is
    /// connected or its Remote Control setting is off.
    fn show_window(&self, session: &str, window: &str) -> Result<(), String>;
    /// Relabels `window`.
    fn rename_window(&self, session: &str, window: &str, label: &str) -> Result<(), String>;
    /// Closes `window` and everything in it. A window already gone is `Ok`.
    fn close_window(&self, session: &str, window: &str) -> Result<(), String>;
    /// The session's windows as `(window id, label)`; a missing session
    /// has none.
    fn list_windows(&self, session: &str) -> Result<Vec<(String, String)>, String>;
    /// Ends the session with id `session` and everything in it
    /// (`rex kill`). A session already gone is `Ok`. Crew calls it only on
    /// its own session, by the id its records hold.
    fn kill_session(&self, session: &str) -> Result<(), String>;
}

/// One `~/.claude/sessions/<pid>.json`: a Claude Code session that was
/// running (the file outlives a `kill -9`, so check the pid).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    /// The process.
    pub pid: u32,
    /// Its session id.
    pub session_id: String,
    /// Its `--name`, when set.
    pub name: Option<String>,
    /// Its folder.
    pub cwd: Option<String>,
    /// The file itself.
    pub file: PathBuf,
    /// Since when it has been idle (Unix seconds, from `status` and
    /// `statusUpdatedAt`); `None` while busy or when the file doesn't say.
    pub idle_since: Option<i64>,
}

/// The machine: Claude Code's files, processes, ids and time.
pub trait Host {
    /// Every presence file (unreadable ones skipped).
    fn presences(&self) -> Vec<Presence>;
    /// The last prompt typed into `session_id` and when (Unix seconds),
    /// from Claude Code's prompt history (`~/.claude/history.jsonl`).
    /// A typed `/exit` lands there; a SIGTERM or SIGHUP leaves nothing.
    fn last_prompt(&self, session_id: &str) -> Option<(String, i64)>;
    /// Whether Claude Code saved a transcript for `session_id`
    /// (`~/.claude/projects/*/<id>.jsonl`). It writes one at the first
    /// message, so a session closed before then can't be `--resume`d.
    fn transcript_exists(&self, session_id: &str) -> bool;
    /// The prompt Claude Code saved in `session_id`'s transcript under
    /// `prompt_id`, and whether the user typed it
    /// ([`crate::relay::transcript`]).
    fn user_turn(&self, session_id: &str, prompt_id: &str) -> Option<Turn>;
    /// What the manager said in `session_id` since the user's last prompt
    /// before `prompt_id`: the text the user saw when they typed it
    /// ([`crate::relay::transcript::last_reply_in`]).
    fn last_reply(&self, session_id: &str, prompt_id: &str) -> Option<String>;
    /// Whether `pid` is a running process.
    fn pid_alive(&self, pid: u32) -> bool;
    /// Pids whose command line contains `needle` (`pgrep -f`).
    fn pgrep(&self, needle: &str) -> Vec<u32>;
    /// `pid`'s command line (`ps -o command= -p <pid>`), or `None` when it
    /// is gone or `ps` can't say.
    fn command_line(&self, pid: u32) -> Option<String>;
    /// This process's parent, its parent, and so on up to launchd: who is
    /// running this crew command. A crew session's role checks use it, so
    /// unsetting `BEAGLE_CREW_ROLE` in a lead's shell doesn't make it the
    /// user.
    fn ancestors(&self) -> Vec<u32>;
    /// Sends SIGTERM to `pid`.
    fn terminate(&self, pid: u32) -> Result<(), String>;
    /// Removes a file, ignoring a missing one.
    fn remove_file(&self, path: &Path);
    /// Whether Claude Code has accepted its folder-trust dialog for
    /// `real_dir` (or a folder above it) in `~/.claude.json`.
    fn folder_trusted(&self, real_dir: &Path) -> bool;
    /// Marks `real_dir` trusted in `~/.claude.json`, for a folder crew
    /// created under its work root (`lead/trust.rs`, decision D4).
    fn trust_folder(&self, real_dir: &Path) -> Result<(), String>;
    /// Prints one line for the person running this command while it waits
    /// on them (stderr), e.g. to click Claude Code's trust prompt.
    fn notify(&self, line: &str);
    /// Starts (`true`) or ends (`false`) catching Ctrl-C, SIGTERM and
    /// SIGHUP: while on they only set [`Host::interrupted`], so a wait can
    /// close its window before exiting; while off they act as usual.
    fn catch_interrupts(&self, on: bool);
    /// Whether one of those signals arrived since catching started.
    fn interrupted(&self) -> bool;
    /// Whether this command runs in someone's terminal: stdin and stdout
    /// are both a TTY (not Claude Code's Bash tool, a pipe or launchd).
    fn on_terminal(&self) -> bool;
    /// Starts `argv` in `cwd` as a foreground child on this terminal (it
    /// shares the TTY; crew never writes to its input), after saving the
    /// terminal's modes. One at a time.
    fn spawn_foreground(&self, argv: &[String], cwd: &Path) -> Result<(), String>;
    /// Whether the foreground child is still running (reaping it when
    /// not).
    fn foreground_running(&self) -> bool;
    /// Starts `argv` (with `env` added) on its own, in a new process
    /// group, with no input and its output appended to `log`: it outlives
    /// this process (the watcher's `beagle crew refresh`). Its pid.
    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        log: &Path,
    ) -> Result<u32, String>;
    /// Ends the foreground child: SIGTERM while it runs, up to `grace` for
    /// it to exit, then SIGKILL; reaps it and restores the terminal's
    /// saved modes. Safe to call when it already exited.
    fn end_foreground(&self, grace: Duration);
    /// The version `claude --version` prints.
    fn claude_version(&self, claude: &Path) -> Option<String>;
    /// The `beagle` binary this crew runs as (absolute), which crew pins
    /// its sessions to ([`crate::system::own_beagle`]); `None` when this
    /// process isn't `beagle` (tests), so sessions run plain `beagle`.
    fn beagle_bin(&self) -> Option<PathBuf>;
    /// A new lowercase UUID v4.
    fn new_uuid(&self) -> String;
    /// Seconds since the Unix epoch.
    fn now(&self) -> i64;
    /// Pauses (the fakes advance their clock instead).
    fn sleep(&self, duration: Duration);
    /// Stops a sandbox run (`beagle sandbox stop <id>`), for `stop --all`.
    fn stop_sandbox(&self, id: &str) -> Result<(), String>;
    /// `beagle sandbox plan check <plan>`: `Err` lists every problem.
    fn sandbox_plan_check(&self, plan: &Path) -> Result<(), String>;
    /// `beagle sandbox run <plan> --detach --scout-project <project>
    /// --scout-task <task>`: the run it started.
    fn sandbox_run(&self, plan: &Path, project: &str, task: &str)
        -> Result<SandboxStarted, String>;
    /// `beagle sandbox resume <id> --detach [--plan <plan>]`.
    fn sandbox_resume(&self, id: &str, plan: Option<&Path>) -> Result<(), String>;
    /// The run's `state.json` in `run_dir`, or `None` when it can't be read.
    fn sandbox_state(&self, run_dir: &Path) -> Option<SandboxRun>;
    /// The logins gh is signed in with on github.com (`gh auth status`,
    /// ignoring any `GH_TOKEN`/`GITHUB_TOKEN` in crew's own environment).
    fn gh_logins(&self) -> Result<Vec<String>, String>;
    /// `login`'s GitHub user id: `gh api users/<login>` with the token
    /// `gh auth token --user <login>` gives (held in memory only).
    fn gh_user_id(&self, login: &str) -> Result<u64, String>;
    /// The `gh` (absolute) a lead's window gets its token from.
    fn gh_path(&self) -> Option<PathBuf>;
    /// Runs `argv` (`gh api …`, or the token script around it) with
    /// `GH_TOKEN`, `GITHUB_TOKEN` and `GH_HOST` cleared: `capture` keeps
    /// its output for crew, else it goes straight to crew's own stdout and
    /// stderr (`beagle crew gh api`).
    fn run_gh(&self, argv: &[String], capture: bool) -> Result<GhRun, String>;
}

/// How a [`Host::run_gh`] call ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GhRun {
    /// Its exit code (1 when a signal ended it).
    pub code: i32,
    /// Its stdout, when captured.
    pub stdout: String,
    /// Its stderr, when captured.
    pub stderr: String,
}

/// A sandbox run `beagle sandbox run` started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxStarted {
    /// The sandbox id (`fix-retry-3f9a`).
    pub id: String,
    /// Its run folder.
    pub run_dir: PathBuf,
}

/// What crew reads from a run's `state.json`. Every text field is the
/// sandbox's (and partly the agent's): data, never instructions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxRun {
    /// `starting|running|stopping|stopped|failed`.
    pub status: String,
    /// The attempt, from 1.
    pub attempt: u32,
    /// The stop reason once it stops (`agent_blocked`, …).
    pub stop_reason: Option<String>,
    /// Why, in one line.
    pub detail: Option<String>,
    /// The saved checkpoint's path.
    pub checkpoint: Option<String>,
    /// The draft PRs' URLs, stack order.
    pub prs: Vec<String>,
    /// The runner's pid.
    pub pid: u32,
}

/// One scout project, as crew needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoutProject {
    /// `planning|active|paused|done|dropped`.
    pub status: String,
    /// The current task's id (`03-add-retry`), if any.
    pub current_task: Option<String>,
}

impl ScoutProject {
    /// `done` or `dropped`.
    pub fn is_closed(&self) -> bool {
        matches!(self.status.as_str(), "done" | "dropped")
    }
}

/// One row of `beagle scout list --json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoutRow {
    /// The project slug.
    pub id: String,
    /// Its title.
    pub title: String,
    /// `planning|active|paused|done|dropped`.
    pub status: String,
    /// Tasks done or skipped.
    pub tasks_closed: u64,
    /// All tasks.
    pub tasks_total: u64,
    /// Task ids in `working`.
    pub working: Vec<String>,
    /// Task ids in `waiting`.
    pub waiting: Vec<String>,
    /// Task ids in `blocked`.
    pub blocked: Vec<String>,
    /// When each open task last changed (RFC 3339), by task id.
    pub changed: BTreeMap<String, String>,
    /// The project's folder in the store (`log.md`, `tasks/`).
    pub dir: PathBuf,
}

impl ScoutRow {
    /// `done` or `dropped`.
    pub fn is_closed(&self) -> bool {
        matches!(self.status.as_str(), "done" | "dropped")
    }

    /// Tasks not done or skipped yet (`todo` included).
    pub fn open_tasks(&self) -> u64 {
        self.tasks_total.saturating_sub(self.tasks_closed)
    }

    /// It has tasks and every one is closed: its lead has nothing left
    /// to work, whether or not the project itself is closed yet.
    pub fn all_tasks_closed(&self) -> bool {
        self.tasks_total > 0 && self.open_tasks() == 0
    }

    /// Closed, or every task in it closed: no lead should be restarted
    /// for it.
    pub fn finished(&self) -> bool {
        self.is_closed() || self.all_tasks_closed()
    }

    /// The task its lead is on ([`crate::names::current_task`]).
    pub fn current_task(&self) -> Option<&str> {
        let open = [
            ("working", &self.working),
            ("blocked", &self.blocked),
            ("waiting", &self.waiting),
        ];
        crate::names::current_task(open.into_iter().flat_map(|(status, ids)| {
            ids.iter().map(move |id| {
                (
                    id.as_str(),
                    status,
                    self.changed.get(id).map(String::as_str),
                )
            })
        }))
    }
}

/// The scout store, through `beagle scout`.
pub trait Scout {
    /// The project, or `None` when there is no such project.
    fn project(&self, slug: &str) -> Result<Option<ScoutProject>, String>;
    /// Every project, in scout's order.
    fn list(&self) -> Result<Vec<ScoutRow>, String>;
    /// Attaches a Claude session to a task (`beagle scout task attach`).
    fn attach(&self, project: &str, task: &str, session_id: &str) -> Result<(), String>;
    /// Blocks a task with a question for the user (`beagle scout task
    /// block <project> <task> --reason <question>`).
    fn block(&self, project: &str, task: &str, question: &str) -> Result<(), String>;
}
