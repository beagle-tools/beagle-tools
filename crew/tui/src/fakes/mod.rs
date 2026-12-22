//! Fake Rex, host and scout over one shared [`World`]: windows run a fake
//! `claude` that writes a presence file, obeys `/exit` and SIGTERM unless
//! told not to, and can be `kill -9`ed.
//!
//! Compiled for crew's own tests and, with the `fakes` feature, for other
//! crates' tests (`beagle/tests/crew_lifecycle/` pairs them with a real
//! scout store). Never part of a build that ships.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::ports::{Presence, SandboxRun, ScoutProject, ScoutRow, WindowSpec};

mod host;
mod ports;

pub use ports::{FakeHost, FakeRex, FakeScout, REMOTE_CONTROL_OFF};

/// A program started on its own: (argv, env).
pub type Detached = (Vec<String>, Vec<(String, String)>);

/// A fake process.
#[derive(Debug, Clone)]
pub struct Proc {
    /// Still running.
    pub alive: bool,
    /// Its command line, for `pgrep`.
    pub argv: String,
    /// How it ended: 0 for a clean exit, 137 for `kill -9`.
    pub exit_code: Option<i32>,
}

/// A fake window.
#[derive(Debug, Clone)]
pub struct Window {
    /// The Rex session it is in.
    pub session: String,
    /// Its label.
    pub label: String,
    /// Its one block.
    pub block: String,
    /// What it was opened with.
    pub spec: WindowSpec,
    /// Closed by crew (or the fake SIGHUP).
    pub closed: bool,
}

/// What the fake user does at Claude Code's folder-trust prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserAct {
    /// Clicks "Yes, I trust this folder": `~/.claude.json` records it and
    /// Claude comes up (its presence file appears).
    Trust,
    /// Picks "No, exit": Claude exits 0.
    Decline,
    /// Presses Ctrl-C in the terminal running the crew command.
    Interrupt,
}

/// Everything the fakes share, plus knobs.
#[allow(clippy::struct_excessive_bools)] // knobs, one per failure a test switches on
#[derive(Debug, Default)]
pub struct World {
    /// Rex sessions as `(id, label)`.
    pub sessions: Vec<(String, String)>,
    /// Every window ever opened, by id.
    pub windows: BTreeMap<String, Window>,
    /// Block id → the pid running in it.
    pub blocks: BTreeMap<String, u32>,
    /// Every process, by pid.
    pub procs: BTreeMap<u32, Proc>,
    /// Claude's presence files (`~/.claude/sessions/<pid>.json`).
    pub presences: Vec<Presence>,
    /// Everything typed or pressed, as `(block, text)`; keys as `<key>`.
    pub typed: Vec<(String, String)>,
    /// Windows focused, in order.
    pub focused: Vec<String>,
    /// `scout task attach` calls as `(project, task, session)`.
    pub attached: Vec<(String, String, String)>,
    /// What `Scout::project` answers.
    pub projects: BTreeMap<String, ScoutProject>,
    /// What `Scout::list` answers.
    pub rows: Vec<ScoutRow>,
    /// The fake clock (Unix seconds); `Host::sleep` advances it.
    pub clock: i64,
    next: u32,
    pending_exit: Option<String>,
    /// What sits in the input box (`❯ …`) of every pane.
    pub input: Option<String>,
    /// A whole screen for one pane, by block id: `capture` answers it
    /// first. Enter or Escape there clears it (the dialog closed).
    pub screens: BTreeMap<String, String>,
    /// Enter and Escape leave a pane's `screens` entry as it is.
    pub screen_sticks: bool,
    /// A pane's screen with its control sequences, by block id: what
    /// `capture_vt` answers first (else the text screen, unstyled).
    pub vt_screens: BTreeMap<String, String>,
    /// `capture_vt` fails (an older Rex): crew falls back to the text.
    pub vt_fails: bool,
    // Knobs.
    /// `claude` dies at once: no process, no presence file.
    pub claude_fails: bool,
    /// The folder-trust dialog shows on screen.
    pub trust_dialog: bool,
    /// `~/.claude.json` has not trusted the folder: a window opened now
    /// shows the trust dialog and writes no presence file until trusted.
    pub untrusted: bool,
    /// Folders crew marked trusted itself (`Host::trust_folder`).
    pub trusted_by_crew: Vec<PathBuf>,
    /// Crew's trust write is lost (a running Claude rewrote the file).
    pub trust_write_lost: bool,
    /// The fake user acts after this many `Host::sleep`s.
    pub user_acts: Option<(u32, UserAct)>,
    /// Lines crew printed for the user (`Host::notify`).
    pub notices: Vec<String>,
    /// Whether crew is catching Ctrl-C now.
    pub catching: bool,
    /// Ctrl-C arrived while catching.
    pub interrupted: bool,
    /// Presence files of Claudes still at the trust dialog.
    pub pending_presences: Vec<Presence>,
    /// `/exit` does nothing.
    pub ignores_exit: bool,
    /// SIGTERM does nothing.
    pub ignores_term: bool,
    /// Enters lost before Claude's input box takes them (after a resume).
    pub swallow_enters: u32,
    /// When set, a lead asked to stop runs `beagle crew ready` here.
    pub writes_handoff: Option<PathBuf>,
    /// `beagle sandbox stop` calls.
    pub sandboxes_stopped: Vec<String>,
    /// `beagle sandbox run` calls: (the plan's text, project, task). The
    /// run gets id `run-<n>` and folder `/runs/run-<n>`, running.
    pub sandbox_runs: Vec<(String, String, String)>,
    /// `beagle sandbox resume` calls: (id, the `--plan` text).
    pub sandbox_resumes: Vec<(String, Option<String>)>,
    /// Each run's `state.json`, by run folder.
    pub sandbox_states: BTreeMap<PathBuf, SandboxRun>,
    /// `beagle sandbox run`/`resume` fail with this.
    pub sandbox_fails: Option<String>,
    /// `beagle sandbox plan check` fails with this.
    pub plan_problems: Option<String>,
    /// `beagle scout task block` calls: (project, task, question).
    pub blocked: Vec<(String, String, String)>,
    /// Claude's prompt history: (session id, text, Unix seconds).
    pub history: Vec<(String, String, i64)>,
    /// Like real Rex: the pane closes when its program ends, so the exit
    /// code is lost (`wait_exit` answers `Exited(None)`).
    pub rex_loses_exit: bool,
    /// Sessions closed before their first message: no transcript.
    pub no_transcript: Vec<String>,
    /// Prompts saved in transcripts: (session id, prompt id, text).
    pub user_turns: Vec<(String, String, String)>,
    /// Raw transcript lines, read like Claude Code's when `user_turns`
    /// has no match: (session id, JSON line).
    pub transcript_lines: Vec<(String, String)>,
    /// The manager's last reply in a session: (session id, text).
    pub replies: Vec<(String, String)>,
    /// The crew command runs in a terminal (`Host::on_terminal`).
    pub tty: bool,
    /// The foreground child on that terminal (`Host::spawn_foreground`).
    pub foreground: Option<u32>,
    /// Every foreground child started: (argv, folder).
    pub foreground_runs: Vec<(Vec<String>, PathBuf)>,
    /// Programs started on their own (`Host::spawn_detached`): (argv, env).
    pub detached: Vec<Detached>,
    /// `Host::spawn_detached` fails with this.
    pub detached_fails: Option<String>,
    /// Times crew put the terminal's modes back (`Host::end_foreground`).
    pub terminal_restored: u32,
    /// The Rex app refuses actions (its Remote Control setting is off).
    pub remote_control_off: bool,
    /// Windows the Rex app was switched to (`Rex::show_window`).
    pub shown: Vec<String>,
    /// The crew command's parent chain (`Host::ancestors`); empty is a
    /// terminal outside any crew session.
    pub ancestors: Vec<u32>,
    /// Pids sent SIGTERM (`Host::terminate`), in order.
    pub terminated: Vec<u32>,
    /// Sessions ended with `Rex::kill_session`, in order.
    pub killed_sessions: Vec<String>,
    /// What `Host::beagle_bin` answers: crew's own `beagle`. `None` (the
    /// default) is a crew not running as `beagle`: sessions use plain
    /// `beagle`.
    pub beagle_bin: Option<PathBuf>,
    /// The logins `gh auth status` lists.
    pub gh_logins: Vec<String>,
    /// GitHub user ids `gh api users/<login>` answers, by login.
    pub gh_ids: BTreeMap<String, u64>,
    /// Logins crew looked up with `gh api users/<login>`, in order.
    pub gh_id_lookups: Vec<String>,
    /// Every `Host::run_gh` argv, in order (`beagle crew gh api`).
    pub gh_runs: Vec<Vec<String>>,
    /// The repo (`owner/repo`) of each review thread, by id: what the
    /// thread lookup answers (nothing for an id not here).
    pub gh_threads: BTreeMap<String, String>,
    /// The exit code `gh api` run through to the caller gives.
    pub gh_exit: i32,
    /// What a captured `gh pr view <n> … --json …` prints, by PR number
    /// (gh exits 1 for a number not here).
    pub gh_prs: BTreeMap<u64, String>,
}

impl World {
    /// An empty world at a fixed clock, shared by the fakes.
    pub fn new() -> RefCell<Self> {
        RefCell::new(Self {
            clock: 1_797_000_000,
            next: 100,
            ..Self::default()
        })
    }

    fn id(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}:{}", self.next)
    }

    /// A process outside crew (another session, a stray `--resume`).
    pub fn spawn(&mut self, argv: &str) -> u32 {
        self.next += 1;
        let pid = self.next;
        self.procs.insert(
            pid,
            Proc {
                alive: true,
                argv: argv.to_owned(),
                exit_code: None,
            },
        );
        pid
    }

    /// `kill -9`: the process dies (exit 137), its presence file stays.
    pub fn kill9(&mut self, pid: u32) {
        self.end(pid, 137);
    }

    fn end(&mut self, pid: u32, code: i32) {
        if let Some(p) = self.procs.get_mut(&pid) {
            if p.alive {
                p.exit_code = Some(code);
            }
            p.alive = false;
        }
    }

    /// The user types `/exit` in `pid`'s pane: the prompt lands in the
    /// history, Claude exits 0 and removes its presence file.
    pub fn type_exit(&mut self, pid: u32) {
        if let Some(p) = self.presences.iter().find(|p| p.pid == pid) {
            let entry = (p.session_id.clone(), "/exit".to_owned(), self.clock);
            self.history.push(entry);
        }
        self.exit(pid);
    }

    /// SIGTERM or SIGHUP (a Mac restart, Rex going away): Claude shuts down
    /// gracefully and removes its presence file, but nothing was typed.
    pub fn term(&mut self, pid: u32) {
        self.end(pid, 143);
        self.presences.retain(|p| p.pid != pid);
    }

    /// A clean exit (0): the presence file goes too.
    pub fn exit(&mut self, pid: u32) {
        self.end(pid, 0);
        self.presences.retain(|p| p.pid != pid);
    }

    fn press_enter(&mut self) {
        if self.swallow_enters > 0 {
            self.swallow_enters -= 1;
        } else {
            self.input = None;
        }
    }

    /// Windows not closed.
    pub fn open_windows(&self) -> Vec<&Window> {
        self.windows.values().filter(|w| !w.closed).collect()
    }

    /// Whether `pid` runs.
    pub fn alive(&self, pid: u32) -> bool {
        self.procs.get(&pid).is_some_and(|p| p.alive)
    }
}

impl World {
    /// A new Claude's presence file; like Claude Code, none while the
    /// trust dialog shows (it appears when the user trusts the folder).
    pub(crate) fn add_presence(&mut self, p: Presence) {
        if self.untrusted || self.trust_dialog {
            self.pending_presences.push(p);
        } else {
            self.presences.push(p);
        }
    }

    /// Crew starts or stops catching Ctrl-C.
    pub(crate) fn catch(&mut self, on: bool) {
        self.catching = on;
        if on {
            self.interrupted = false;
        }
    }

    /// The fake user's act, when its time has come (called on each sleep).
    pub(crate) fn tick_user(&mut self) {
        let Some((n, act)) = self.user_acts else {
            return;
        };
        if n > 0 {
            self.user_acts = Some((n - 1, act));
            return;
        }
        self.user_acts = None;
        match act {
            UserAct::Trust => {
                (self.untrusted, self.trust_dialog) = (false, false);
                let up = std::mem::take(&mut self.pending_presences);
                self.presences.extend(up);
            }
            UserAct::Decline => {
                for p in std::mem::take(&mut self.pending_presences) {
                    self.end(p.pid, 0);
                }
                if let Some(pid) = self.foreground {
                    self.end(pid, 0);
                }
            }
            UserAct::Interrupt => self.interrupted = self.catching,
        }
    }

    /// Run `id` stops with `reason` at its current attempt (`state.json`
    /// as the sandbox leaves it after teardown).
    pub fn sandbox_stops(&mut self, id: &str, reason: &str, detail: &str) {
        let dir = PathBuf::from(format!("/runs/{id}"));
        let run = self.sandbox_states.entry(dir.clone()).or_default();
        "stopped".clone_into(&mut run.status);
        run.stop_reason = Some(reason.to_owned());
        run.detail = Some(detail.to_owned());
        run.checkpoint = Some(dir.join("checkpoint.md").display().to_string());
    }
}

/// The value after `flag` in `argv`.
pub fn flag<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let i = argv.iter().position(|a| a == flag)?;
    argv.get(i + 1).map(String::as_str)
}
