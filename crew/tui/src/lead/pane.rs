//! Typing crew's `[crew]` lines into a lead's pane.
//!
//! Right after a resume, Claude's presence file exists before its input
//! box takes Enter: the line was typed but not sent (seen live). So crew
//! checks the screen and presses Enter again until the line has left the
//! prompt.

use super::{Crew, Report};
use crate::state::LeadRecord;

/// Extra Enters crew tries before giving up.
const RETRIES: usize = 5;

impl Crew<'_> {
    /// Types `line` and Enter into the lead's pane, then makes sure it was
    /// sent. A failure is a warning in `out`; the lead runs either way.
    /// Audited as `nudge.sent` with its `kind` (`brief`, `restart`, `stop`,
    /// `retire`), never its text.
    pub(super) fn type_line(&self, rec: &LeadRecord, kind: &str, line: &str, out: &mut Report) {
        let (s, b) = (&rec.rex.session_id, &rec.rex.block_id);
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
            return;
        }
        for attempt in 0..RETRIES {
            self.host.sleep(self.timing.poll * 3);
            let screen = self.rex.capture(s, b).unwrap_or_default();
            if !still_in_prompt(&screen, line) {
                return;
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
