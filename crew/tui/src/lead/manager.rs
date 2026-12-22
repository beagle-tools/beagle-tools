//! `beagle crew manager`: open, focus or resume the one manager chat
//! (`crew/docs/design.md`, "Roles" and "Names"): window `manager` in the
//! crew Rex session, Claude name `crew-manager`, `[roles.manager]` model,
//! effort and folder, record `manager.json`. Same rules as a lead: one
//! lock, every sign of life checked before a resume, never a twin.

use std::path::PathBuf;

use super::seat::Seat;
use super::{Crew, Report};
use crate::names;
use crate::state::LeadRecord;

/// The manager's lock: `_` can't start a project slug, so no project's
/// lock shares it.
pub(super) const LOCK: &str = "_manager";

impl Crew<'_> {
    /// `beagle crew manager [--fresh]`: focus a live manager, resume a dead
    /// one, else start one. `--fresh` replaces a dead manager's session
    /// with a new one (it refuses a live one: exit it first).
    pub fn manager(&self, fresh: bool) -> Result<Report, String> {
        self.refuse_lead_role("", "manager")?;
        let _lock = self.lock(LOCK)?;
        let Some(mut rec) = self.state.read_manager()? else {
            self.refuse_if_stopped("")?;
            return self.start_manager(Vec::new());
        };
        if let Some(pid) = self.alive(&rec) {
            if fresh {
                return Err(format!(
                    "the manager is running (pid {pid}); type /exit in its window, then run \
                     `beagle crew manager --fresh` again"
                ));
            }
            return self.focus_manager(&mut rec, pid);
        }
        self.refuse_if_stopped("")?;
        let empty = !self.host.transcript_exists(&rec.session_id);
        if fresh || empty {
            let mut previous = rec.previous_sessions.clone();
            previous.push(rec.session_id.clone());
            let mut out = Vec::new();
            if empty && !fresh {
                out.push(format!(
                    "the manager's session {} closed before its first message, so it has no \
                     transcript to resume; starting a new one",
                    rec.session_id
                ));
            }
            self.close_old_window(&rec);
            out.extend(self.start_manager(previous)?);
            return Ok(out);
        }
        let pid = match self.relaunch(&mut rec, names::MANAGER_WINDOW.to_owned(), None) {
            Ok(pid) => pid,
            Err(e) => {
                self.audit(
                    "manager.resume",
                    "",
                    Some(&rec.session_id),
                    "error",
                    serde_json::json!({ "error": crate::audit::first_line(&e) }),
                );
                return Err(e);
            }
        };
        self.audit_launch("manager.resume", &rec, pid, None);
        let mut out = vec![format!(
            "manager resumed (session {}, pid {pid}), window \"{}\"",
            rec.session_id,
            names::MANAGER_WINDOW
        )];
        out.extend(self.prompt_warning(&rec));
        Ok(out)
    }

    /// The manager's folder: `[roles.manager] dir`, else `<state>/manager`.
    /// Created when missing.
    pub fn manager_dir(&self) -> Result<PathBuf, String> {
        let configured = self
            .config
            .roles
            .manager
            .as_ref()
            .and_then(|m| m.dir.as_deref())
            .map(crate::config::expand);
        let dir = configured.unwrap_or_else(|| self.state.root().join("manager"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("folder {}: {e}", dir.display()))?;
        Ok(dir)
    }

    pub(super) fn start_manager(&self, previous: Vec<String>) -> Result<Report, String> {
        let dir = self.manager_dir()?;
        let fresh = !previous.is_empty();
        let action = if fresh {
            "manager.fresh"
        } else {
            "manager.start"
        };
        let (rec, pid) = match self.launch_new(
            "",
            names::manager_name(&self.rex_label),
            &dir,
            names::MANAGER_WINDOW.to_owned(),
            previous,
        ) {
            Ok(started) => started,
            Err(e) => {
                self.audit(
                    action,
                    "",
                    None,
                    "error",
                    serde_json::json!({ "error": crate::audit::first_line(&e) }),
                );
                return Err(e);
            }
        };
        self.audit_launch(action, &rec, pid, None);
        Ok(vec![format!(
            "manager started (session {}, pid {pid}) in {}, window \"{}\"",
            rec.session_id,
            rec.dir.display(),
            rec.window_label
        )])
    }

    fn focus_manager(&self, rec: &mut LeadRecord, pid: u32) -> Result<Report, String> {
        let mut out = vec![format!(
            "manager is alive (pid {pid}, session {}); focusing it",
            rec.session_id
        )];
        if rec.state != crate::state::LeadState::Alive || rec.pid != Some(pid) {
            rec.state = crate::state::LeadState::Alive;
            rec.pid = Some(pid);
            Seat::Manager.save(&self.state, rec)?;
        }
        if self.from_terminal() {
            self.bring_to_front(&rec.rex.session_id, &rec.rex.window_id, &rec.window_label);
        } else if let Err(e) = self
            .rex
            .focus_window(&rec.rex.session_id, &rec.rex.window_id)
        {
            out.push(format!("warning: could not focus its window: {e}"));
        }
        out.extend(self.prompt_warning(rec));
        Ok(out)
    }
}

/// What happened to a line crew tried to give the manager
/// ([`Crew::tell_manager`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// Typed into its pane and sent.
    Sent,
    /// The manager is running but its input box isn't empty (the user is
    /// typing, or a dialog is up): try again later, never type over it.
    Busy,
    /// No manager is running.
    Absent,
}

impl Crew<'_> {
    /// Types crew's `line` into the manager's pane, if a manager is running
    /// and its input box is empty. Audited as `nudge.sent` (kind `kind`).
    /// Warnings go to `out`.
    pub fn tell_manager(&self, kind: &str, line: &str, out: &mut Report) -> Told {
        self.tell_manager_text(kind, line, super::MAX_LINE, out)
    }

    /// [`Crew::tell_manager`] for a line of up to `max` characters (the
    /// batched `needs you` line, which lists every open block).
    pub fn tell_manager_text(&self, kind: &str, line: &str, max: usize, out: &mut Report) -> Told {
        let rec = match self.state.read_manager() {
            Ok(Some(rec)) => rec,
            Ok(None) => return Told::Absent,
            Err(e) => {
                out.push(format!("manager: {e}"));
                return Told::Absent;
            }
        };
        if self.alive(&rec).is_none() {
            return Told::Absent;
        }
        let screen = self
            .rex
            .capture(&rec.rex.session_id, &rec.rex.block_id)
            .unwrap_or_default();
        if !prompt_is_empty(&screen) {
            return Told::Busy;
        }
        self.type_text(&rec, kind, line, max, out);
        Told::Sent
    }
}

/// Whether `screen` ends on Claude Code's empty input line (`❯` and
/// nothing after it). No input line at all (a permission dialog, a
/// menu) counts as not empty: typing there could pick an option.
pub(crate) fn prompt_is_empty(screen: &str) -> bool {
    screen
        .lines()
        .rev()
        .find_map(|l| l.trim_start().strip_prefix('❯'))
        .is_some_and(|input| input.trim().is_empty())
}
