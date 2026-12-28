//! Typing crew's `[crew]` lines into a lead's pane.
//!
//! Right after a resume, Claude's presence file exists before its input
//! box takes Enter: the line was typed but not sent (seen live). So crew
//! checks the screen and presses Enter again until the line has left the
//! prompt.

use super::{Crew, Report};
use crate::state::LeadRecord;

/// The longest line crew types into a pane.
pub const MAX_LINE: usize = 400;

/// Extra Enters crew tries before giving up.
const RETRIES: usize = 5;

impl Crew<'_> {
    /// Types `line` and Enter into the lead's pane, then makes sure it was
    /// sent. A failure is a warning in `out`; the lead runs either way.
    /// Audited as `nudge.sent` with its `kind` (`brief`, `restart`, `stop`,
    /// `retire`, `finish`, …), never its text.
    ///
    /// The line is made one clean line of at most [`MAX_LINE`] characters
    /// first: a newline or escape sequence in it would press keys in the
    /// pane (submit early, type a second line), and crew's lines are fixed
    /// text anyway.
    pub(crate) fn type_line(&self, rec: &LeadRecord, kind: &str, line: &str, out: &mut Report) {
        self.type_text(rec, kind, line, MAX_LINE, out);
    }

    /// [`Crew::type_line`] for a line of up to `max` characters (a relayed
    /// answer). Whether it left the input box. A line for the manager is
    /// noted first (`relay::typed`), so a piece of it is never the user's.
    pub(crate) fn type_text(
        &self,
        rec: &LeadRecord,
        kind: &str,
        line: &str,
        max: usize,
        out: &mut Report,
    ) -> bool {
        let line = &crate::names::clean(line, max);
        let (s, b) = (&rec.rex.session_id, &rec.rex.block_id);
        let manager = self.state.read_manager().ok().flatten();
        if manager.is_some_and(|m| m.session_id == rec.session_id) {
            if let Err(e) = crate::relay::typed::record(&self.state, line, self.host.now()) {
                out.push(format!("warning: {e}"));
            }
        }
        let sent = self.rex.send_text(s, b, line).and_then(|()| {
            self.host.sleep(self.timing.poll);
            self.rex.send_key(s, b, "enter")
        });
        self.audit(
            "nudge.sent",
            &rec.project,
            Some(&rec.session_id),
            if sent.is_ok() { "ok" } else { "error" },
            serde_json::json!({ "kind": kind }),
        );
        if let Err(e) = sent {
            out.push(format!("warning: could not type into the lead's pane: {e}"));
            return false;
        }
        for attempt in 0..RETRIES {
            self.host.sleep(self.timing.poll * 3);
            let screen = self.rex.capture(s, b).unwrap_or_default();
            if !still_in_prompt(&screen, line) {
                return true;
            }
            // A carriage return as text, then the key: one of them lands.
            let _ = if attempt % 2 == 0 {
                self.rex.send_text(s, b, "\r")
            } else {
                self.rex.send_key(s, b, "enter")
            };
        }
        out.push(format!(
            "warning: \"{line}\" is still in the lead's input box; press Enter in its window"
        ));
        false
    }
}

/// Whether the prompt line (`❯ …`) on `screen` still starts with `line`.
pub(super) fn still_in_prompt(screen: &str, line: &str) -> bool {
    let head: String = line.chars().take(24).collect();
    screen
        .lines()
        .rev()
        .find_map(|l| l.trim_start().strip_prefix('❯'))
        .is_some_and(|input| input.trim_start().starts_with(&head))
}
