//! Typing the watcher's `[crew] Worker sbx-…` lines into the lead's pane,
//! only when it is free: running, its input box empty (never over the
//! user's draft or into a dialog), and no relayed answer pending to it
//! (the user's answer goes first, and a line typed now could make the
//! lead busy when the relay looks). Until then each line waits in its
//! worker's `untold`, saved in the lead's record, and the next check
//! (a spool event or the 10 s poll) tries again: never dropped.
//!
//! ```text
//! stop handled ──▶ workers[i].untold += line (saved with the stop)
//! check ──▶ lead running? input box empty? no relay pending for the project?
//!   no ──▶ kept for the next check
//!   yes ──▶ each line typed (oldest first) ──▶ untold cleared, saved
//! ```

use super::{set_workers, workers};
use crate::lead::manager::prompt_is_empty;
use crate::lead::{Crew, Report};
use crate::relay::ledger;
use crate::state::LeadRecord;

impl Crew<'_> {
    /// Types every untold worker line of `rec` (whose project lock the
    /// caller holds) if its lead is free, then saves the record.
    pub(super) fn tell_lead(&self, rec: &mut LeadRecord, out: &mut Report) {
        let mut all = workers(rec);
        if all.iter().all(|w| w.untold.is_empty()) || !self.lead_free(rec) {
            return;
        }
        for w in &mut all {
            for line in std::mem::take(&mut w.untold) {
                self.type_line(rec, "worker", &line, out);
            }
        }
        set_workers(rec, &all);
        if let Err(e) = self.state.write_lead(rec) {
            out.push(format!("{}: {e}", rec.project));
        }
    }

    /// Whether crew may type into `rec`'s lead now.
    fn lead_free(&self, rec: &LeadRecord) -> bool {
        if self.alive(rec).is_none() || ledger::pending_for(&self.state, &rec.project) {
            return false;
        }
        let screen = self
            .rex
            .capture(&rec.rex.session_id, &rec.rex.block_id)
            .unwrap_or_default();
        prompt_is_empty(&screen)
    }
}
