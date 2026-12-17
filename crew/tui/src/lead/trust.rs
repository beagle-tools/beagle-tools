//! Claude Code's own folder-trust prompt, for the user to answer, except
//! for a folder crew created under its own work root, which crew marks
//! trusted itself ([`Crew::trust_own_folder`], decision D4, 2026-12-16).
//!
//! ```text
//! the user's terminal (setup/start/lead/manager on a TTY)
//!   ──▶ claude as a foreground child on that TTY ▶ poll ~/.claude.json
//!       trusted ▶ SIGTERM ▶ terminal modes back ▶ "trusted <dir>" ▶ carry on
//!       claude exits untrusted ("No, exit"), Ctrl-C, timeout ▶ cancelled
//! no terminal (the manager's chat) ──▶ a crew Rex window, brought to the front
//!   (`session.select` on the Rex app, else one line naming session and window)
//! ```

use std::path::Path;

use super::seat::Seat;
use super::window::{shows_trust_dialog, WaitError, Waiting};
use super::{Actor, Crew};
use crate::ports::WindowSpec;

/// How [`Crew::trust_folder`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trusted {
    /// `~/.claude.json` already trusted it; no window opened.
    Already,
    /// The user clicked "Yes, I trust this folder".
    Now,
}

impl Crew<'_> {
    /// Marks `real` trusted when it is one of crew's own folders: inside
    /// crew's work root (`work_root`, where crew clones `repo` projects),
    /// not the root itself, and a git checkout. Audited as `trust.granted`.
    /// Whether Claude Code now trusts it (a running Claude may rewrite
    /// `~/.claude.json` and drop the entry: then the old prompt follows).
    pub(super) fn trust_own_folder(&self, real: &Path, project: &str) -> bool {
        let Some(root) = self
            .config
            .work_root()
            .and_then(|r| std::fs::canonicalize(r).ok())
        else {
            return false;
        };
        if real == root || !real.starts_with(&root) || !real.join(".git").exists() {
            return false;
        }
        let wrote = self.host.trust_folder(real);
        let trusted = wrote.is_ok() && self.host.folder_trusted(real);
        self.audit(
            "trust.granted",
            project,
            None,
            if trusted { "ok" } else { "error" },
            serde_json::json!({
                "dir": real.display().to_string(),
                "error": wrote.err(),
            }),
        );
        trusted
    }

    /// Shows `claude` (the manager's runner, no prompt, no session kept)
    /// in `dir` so the user can trust the folder: in this terminal when
    /// the user runs crew in one, else in a crew Rex window brought to the
    /// front and closed after. `again` is the command that asks again.
    pub fn trust_folder(&self, dir: &Path, again: &str) -> Result<Trusted, String> {
        let real =
            std::fs::canonicalize(dir).map_err(|e| format!("folder {}: {e}", dir.display()))?;
        if self.host.folder_trusted(&real) {
            return Ok(Trusted::Already);
        }
        let claude = self.claude_bin(Seat::Manager)?;
        if self.from_terminal() {
            return self
                .trust_on_terminal(&real, &claude.path, again)
                .map(|()| Trusted::Now);
        }
        let name = real
            .file_name()
            .map_or_else(|| "folder".to_owned(), |n| n.to_string_lossy().into_owned());
        let mut spec = WindowSpec {
            session: String::new(),
            label: format!("trust · {name}"),
            cwd: real.clone(),
            env: Vec::new(),
            argv: vec![claude.path.display().to_string()],
        };
        let existed = self.rex.find_session(&self.rex_label)?.is_some();
        let (session, created) = self.open_window(&mut spec)?;
        let waiting = Waiting {
            session: &session,
            created: &created,
            session_id: "",
            dir: &real,
            label: &spec.label,
            again,
        };
        let result = self.trust_in_window(&waiting);
        let _ = self.rex.close_window(&session, &created.window_id);
        // A crew session this step created holds nothing else: end it.
        if !existed && self.rex.list_windows(&session).is_ok_and(|w| w.is_empty()) {
            let _ = self.rex.kill_session(&session);
        }
        result
    }

    fn trust_in_window(&self, w: &Waiting<'_>) -> Result<Trusted, String> {
        let polls = (self.timing.ready.as_millis() / self.timing.poll.as_millis().max(1)).max(1);
        for _ in 0..polls {
            if self
                .rex
                .block_pid(w.session, &w.created.block_id)?
                .is_none()
            {
                return Err(format!(
                    "claude exited in {} before showing its trust prompt",
                    w.dir.display()
                ));
            }
            let screen = self
                .rex
                .capture(w.session, &w.created.block_id)
                .unwrap_or_default();
            if shows_trust_dialog(&screen) {
                return match self.await_trust(w) {
                    Ok(()) => Ok(Trusted::Now),
                    Err(WaitError::NeedsUser(e) | WaitError::Failed(e)) => Err(e),
                };
            }
            if self.host.folder_trusted(w.dir) {
                return Ok(Trusted::Now);
            }
            self.host.sleep(self.timing.poll);
        }
        Err(format!(
            "Claude Code's trust prompt didn't show in {} within {}s",
            w.dir.display(),
            self.timing.ready.as_secs()
        ))
    }
}

impl Crew<'_> {
    /// Whether the user runs this command in their own terminal (stdin and
    /// stdout a TTY), where Claude Code's trust prompt can show in place.
    /// The manager's chat runs crew through Claude Code's Bash tool: no.
    pub fn from_terminal(&self) -> bool {
        self.actor == Actor::User && self.host.on_terminal()
    }

    /// Before opening an untrusted `real` for `project` (empty: the
    /// manager): from the user's terminal, Claude Code's prompt shows there
    /// first ([`Crew::trust_on_terminal`]); otherwise nothing (the window
    /// shows it).
    pub(super) fn trust_first(&self, real: &Path, project: &str) -> Result<(), String> {
        if !self.from_terminal() {
            return Ok(());
        }
        let seat = if project.is_empty() {
            Seat::Manager
        } else {
            Seat::Lead(project)
        };
        let claude = self.claude_bin(seat)?;
        self.trust_on_terminal(real, &claude.path, &again_command(project))
    }

    /// Runs `claude` in `real` as a foreground child on this terminal, so
    /// its own trust prompt shows where the user is looking. Crew never
    /// writes to it: it polls `~/.claude.json` (read-only) and, once the
    /// trust is recorded, ends the child with SIGTERM, puts the terminal
    /// back and says `trusted <dir>`. The child exiting untrusted ("No,
    /// exit"), Ctrl-C and the timeout cancel with one line.
    pub(super) fn trust_on_terminal(
        &self,
        real: &Path,
        claude: &Path,
        again: &str,
    ) -> Result<(), String> {
        self.host.notify(&format!(
            "Claude Code asks below whether it may work in {}: pick \"Yes, I trust this \
             folder\" and crew carries on by itself (Ctrl-C cancels)",
            real.display()
        ));
        self.host.catch_interrupts(true);
        let watched = self
            .host
            .spawn_foreground(&[claude.display().to_string()], real)
            .map_err(|e| format!("couldn't start Claude Code in {}: {e}", real.display()))
            .and_then(|()| {
                let answer = self.watch_foreground(real, again);
                self.host.end_foreground(self.timing.exit);
                answer
            });
        self.host.catch_interrupts(false);
        if watched.is_ok() {
            self.host.notify(&format!("trusted {}", real.display()));
        }
        watched
    }

    fn watch_foreground(&self, real: &Path, again: &str) -> Result<(), String> {
        let polls = (self.timing.trust.as_millis() / self.timing.poll.as_millis().max(1)).max(1);
        for _ in 0..polls {
            if self.host.folder_trusted(real) {
                return Ok(());
            }
            if self.host.interrupted() {
                return Err(format!(
                    "cancelled; {} stays untrusted. `{again}` asks again",
                    real.display()
                ));
            }
            if !self.host.foreground_running() {
                return Err(format!(
                    "Claude Code exited without trusting {} (\"No, exit\" or Ctrl-C); \
                     `{again}` asks again",
                    real.display()
                ));
            }
            self.host.sleep(self.timing.poll);
        }
        Err(format!(
            "nobody answered Claude Code's trust prompt for {} within {}s; `{again}` asks again",
            real.display(),
            self.timing.trust.as_secs()
        ))
    }

    /// Shows a window crew opened to the user: focuses it in its session
    /// and switches the Rex app to it (`session.select`). When the app
    /// refuses (Remote Control off) or isn't there, prints one line naming
    /// the session and window instead.
    pub(super) fn bring_to_front(&self, session: &str, window: &str, label: &str) {
        let _ = self.rex.focus_window(session, window);
        if let Err(e) = self.rex.show_window(session, window) {
            self.host.notify(&switch_line(&self.rex_label, label, &e));
        }
    }
}

/// What to tell the user when crew couldn't switch the Rex app to a
/// window itself (`why`: the app's answer).
pub(crate) fn switch_line(session: &str, label: &str, why: &str) -> String {
    if why.contains("Remote Control") {
        format!(
            "Switch Rex to session `{session}`, window `{label}` (turn on Rex → Settings → \
             General → Remote Control to let crew do this)"
        )
    } else {
        format!(
            "Switch Rex to session `{session}`, window `{label}` (crew couldn't: {})",
            crate::audit::first_line(why)
        )
    }
}

/// The command that starts (or resumes) `project`'s lead, or the manager
/// (`project` empty): what crew tells the user to run.
pub(super) fn again_command(project: &str) -> String {
    if project.is_empty() {
        "beagle crew manager".to_owned()
    } else {
        format!("beagle crew start {project}")
    }
}
