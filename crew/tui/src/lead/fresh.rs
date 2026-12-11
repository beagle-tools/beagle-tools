//! A dead lead whose session has no transcript: Claude Code writes one at
//! the first message, so a lead that died before its brief was taken can't
//! be `--resume`d (`claude` exits at once). Found by the failure drills
//! (`crew/docs/research/drills.md`, drill 7).

use serde_json::json;

use super::{Crew, Report};
use crate::ports::ScoutProject;
use crate::state::{LeadRecord, Restart};

impl Crew<'_> {
    /// A dead lead whose session ended before its first message has no
    /// transcript, so `--resume` would exit at once: start a new session
    /// instead, keeping the old id in `previous_sessions` and the restart
    /// count (so the daily cap still holds).
    pub(super) fn restart_fresh(
        &self,
        rec: &LeadRecord,
        scout: &ScoutProject,
        exit_code: Option<i32>,
    ) -> Result<Report, String> {
        let mut previous = rec.previous_sessions.clone();
        previous.push(rec.session_id.clone());
        let mut out = vec![format!(
            "{}: session {} ended before its first message, so it has no transcript to \
             resume; starting a new one",
            rec.project, rec.session_id
        )];
        self.close_old_window(rec);
        let started = self.start_new(&rec.project, Some(&rec.dir), scout, previous);
        let new = self.state.read_lead(&rec.project)?;
        if let Some(mut new) = new.filter(|n| n.session_id != rec.session_id) {
            let now = self.host.now();
            new.restarts.clone_from(&rec.restarts);
            new.restarts.push(Restart {
                at: crate::state::rfc3339(now),
                at_unix: now,
                exit_code,
                by: self.actor.as_str().to_owned(),
            });
            self.save(&new)?;
            self.audit(
                "lead.fresh",
                &rec.project,
                Some(&new.session_id),
                if started.is_ok() { "ok" } else { "error" },
                json!({ "previous_session": rec.session_id, "why": "no transcript" }),
            );
        }
        out.extend(started?);
        Ok(out)
    }
}
