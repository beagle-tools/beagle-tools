//! `beagle crew setup`'s trust step: Claude Code's own folder-trust prompt
//! for one folder, shown in a crew window for the user to click. Crew
//! never answers it ([`Crew::await_trust`]); the window closes after.

use std::path::Path;

use super::seat::Seat;
use super::window::{shows_trust_dialog, WaitError, Waiting};
use super::Crew;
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
    /// Opens `claude` (the manager's runner, no prompt, no session kept)
    /// in `dir` in the crew Rex session so the user can trust the folder,
    /// waits for their click, and closes the window. `again` is the
    /// command that asks again.
    pub fn trust_folder(&self, dir: &Path, again: &str) -> Result<Trusted, String> {
        let real =
            std::fs::canonicalize(dir).map_err(|e| format!("folder {}: {e}", dir.display()))?;
        if self.host.folder_trusted(&real) {
            return Ok(Trusted::Already);
        }
        let claude = self.claude_bin(Seat::Manager)?;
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

/// The command that starts (or resumes) `project`'s lead, or the manager
/// (`project` empty): what crew tells the user to run.
pub(super) fn again_command(project: &str) -> String {
    if project.is_empty() {
        "beagle crew manager".to_owned()
    } else {
        format!("beagle crew start {project}")
    }
}
