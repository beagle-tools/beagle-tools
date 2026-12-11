//! The limits crew enforces itself, whatever a prompt says
//! (`crew/docs/design.md`, "Hardening map"): the `STOP` latch, `[limits]
//! max_leads`, and what a lead may not run. Each refusal is audited as
//! `limit.refused` with the limit's name.

use super::{Actor, Crew};
use crate::state::LeadState;

impl Crew<'_> {
    /// Refuses when `[limits] max_leads` other leads are alive (the caller
    /// holds `leads.lock`). Audited as `limit.refused`.
    pub(crate) fn check_max_leads(&self, project: &str) -> Result<(), String> {
        let live = self.live_leads(project);
        let max = self.config.limits.max_leads as usize;
        if live < max {
            return Ok(());
        }
        Err(self.refuse(
            project,
            "max_leads",
            format!("{live} lead(s) already running ([limits] max_leads = {max}); stop one first"),
            serde_json::json!({ "live": live, "max": max }),
        ))
    }

    /// A lead may not start, resume or replace leads, nor stop them all,
    /// nor clear STOP: that is the manager's or the user's. A second line
    /// behind the lead's tool rules (`beagle crew start` is denied there).
    pub(crate) fn refuse_lead_role(&self, project: &str, verb: &str) -> Result<(), String> {
        if self.actor != Actor::Lead {
            return Ok(());
        }
        Err(self.refuse(
            project,
            "role",
            format!(
                "a lead may not run `beagle crew {verb}` (BEAGLE_CREW_ROLE=lead); ask the user \
                 or the manager"
            ),
            serde_json::json!({ "verb": verb }),
        ))
    }

    /// Refuses while the `STOP` latch is set (audited as `limit.refused`).
    pub(crate) fn refuse_if_stopped(&self, project: &str) -> Result<(), String> {
        if self.state.stop_latched() {
            return Err(self.refuse(
                project,
                "STOP",
                format!(
                    "the kill switch is on ({}); nothing starts or resumes until \
                     `beagle crew unstop` clears it",
                    self.state.stop_file().display()
                ),
                serde_json::Value::Null,
            ));
        }
        Ok(())
    }

    /// Live leads other than `except`'s.
    pub(super) fn live_leads(&self, except: &str) -> usize {
        self.state
            .lead_projects()
            .iter()
            .filter(|p| p.as_str() != except)
            .filter_map(|p| self.state.read_lead(p).ok().flatten())
            .filter(|r| r.state != LeadState::Retired && self.alive(r).is_some())
            .count()
    }
}
