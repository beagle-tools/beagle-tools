//! The watcher's half of a dialog answer: `<code> yes|no`, typed in the
//! manager chat for a lead's permission prompt (`relay::dialogs`), is
//! pressed in that lead's pane only while the very same prompt is up.
//!
//! ```text
//! pending (hook, dialog) ──▶ typed by the user in the manager chat? (send.rs)
//!   ──▶ still in dialogs.json, same first sighting? ──▶ lead running?
//!   ──▶ capture: same fingerprint?        no ──▶ refused "the prompt changed or closed"
//!   ──▶ yes: cursor on "1. Yes"? ──▶ Enter   (never option 2: it allows for good)
//!       no ─────────────────────────▶ Escape
//!   ──▶ capture again: prompt gone?        no ──▶ refused "the prompt didn't close"
//!   ──▶ ledger sent · audit relay.sent {kind: dialog} · manager told
//! ```
//!
//! Nothing is ever typed into the pane for a dialog: one key, no text.

use serde_json::json;

use super::dialog;
use super::ledger::{self, Entry, Outcome};
use super::send::{Step, WAIT_LEAD};
use crate::lead::Crew;
use crate::state::rfc3339;

/// The `nudge.sent` kind and the audit's `kind` for a dialog answer.
pub const KIND: &str = "dialog";

/// How many times crew looks for the prompt to close after the key.
const CLOSE_CHECKS: u32 = 3;

/// Why an answer is refused when the prompt on screen is not the one the
/// user was asked about.
const CHANGED: &str = "the prompt changed or closed";

impl Crew<'_> {
    /// What to do with the pending dialog answer `e` now (the checks that
    /// need no screen).
    pub(super) fn dialog_step(&self, e: &Entry, now: i64) -> Step {
        let (Some(project), Some(answer)) = (e.project.as_deref(), e.answer.as_deref()) else {
            return Step::Refuse("the ledger line is incomplete".to_owned());
        };
        if !matches!(answer, "yes" | "no") {
            return Step::Refuse("answer yes or no".to_owned());
        }
        if let Some(step) = self.typed_by_user(e, now) {
            return step;
        }
        // Unlike a block's answer, this never waits on a busy lead (the
        // prompt itself is on screen, and it is pressed at once or
        // refused), so the cap is only for a stale answer: it stays.
        if now - e.unix > WAIT_LEAD {
            return Step::Refuse("the answer is too old".to_owned());
        }
        let open = super::dialogs::read(&self.state).into_iter().any(|d| {
            Some(d.code.as_str()) == e.code.as_deref()
                && d.project == project
                && Some(&d.first_seen) == e.blocked_at.as_ref()
        });
        if !open {
            return Step::Refuse(CHANGED.to_owned());
        }
        match self.state.read_lead(project).ok().flatten() {
            Some(rec) if self.alive(&rec).is_some() => Step::Send,
            _ => Step::Refuse(format!("{project}'s lead is not running")),
        }
    }

    /// Presses `e`'s answer on its lead's prompt, if it is still the same
    /// one: a log line, and whether it was pressed and the prompt closed.
    pub(super) fn press(&self, e: &Entry) -> (String, bool) {
        let refuse = |why: &str| (self.finish_dialog(e, Outcome::Refused, Some(why)), false);
        let project = e.project.as_deref().unwrap_or_default();
        let fingerprint = super::dialogs::read(&self.state)
            .into_iter()
            .find(|d| Some(d.code.as_str()) == e.code.as_deref() && d.project == project)
            .map(|d| d.fingerprint);
        let Some(rec) = self.state.read_lead(project).ok().flatten() else {
            return refuse(&format!("{project} has no lead"));
        };
        let (s, b) = (&rec.rex.session_id, &rec.rex.block_id);
        let shown = |rex: &dyn crate::ports::Rex| {
            dialog::find(&rex.capture(s, b).unwrap_or_default())
                .filter(|p| Some(&p.fingerprint) == fingerprint.as_ref())
        };
        let Some(prompt) = shown(self.rex) else {
            return refuse(CHANGED);
        };
        let key = if e.answer.as_deref() == Some("yes") {
            if !prompt.cursor_on_yes() {
                return refuse("the cursor is not on \"1. Yes\" (answer in the lead's window)");
            }
            "enter"
        } else {
            "escape"
        };
        let pressed = self.rex.send_key(s, b, key);
        self.audit(
            "nudge.sent",
            project,
            Some(&rec.session_id),
            if pressed.is_ok() { "ok" } else { "error" },
            json!({ "kind": KIND }),
        );
        if let Err(err) = pressed {
            return refuse(&format!("pressing {key} failed: {err}"));
        }
        for _ in 0..CLOSE_CHECKS {
            self.host.sleep(self.timing.poll);
            if shown(self.rex).is_none() {
                return (self.finish_dialog(e, Outcome::Sent, None), true);
            }
        }
        refuse("the prompt didn't close")
    }

    /// Writes the closing ledger line for dialog answer `e`, audits it
    /// (never the words), tells the manager, and returns a log line.
    pub(super) fn finish_dialog(
        &self,
        e: &Entry,
        outcome: Outcome,
        reason: Option<&str>,
    ) -> String {
        let now = self.host.now();
        let sent = outcome == Outcome::Sent;
        let done = Entry {
            at: rfc3339(now),
            unix: now,
            outcome,
            answer: if sent { e.answer.clone() } else { None },
            message: None,
            reason: reason.map(str::to_owned),
            ..e.clone()
        };
        if let Err(err) = ledger::append(&self.state, &done) {
            eprintln!("beagle crew: warning: relay ledger: {err}");
        }
        let project = e.project.as_deref().unwrap_or_default();
        let code = e.code.as_deref().unwrap_or_default();
        self.audit(
            if sent { "relay.sent" } else { "relay.refused" },
            project,
            Some(&e.session_id),
            if sent { "ok" } else { "refused" },
            json!({ "kind": KIND, "code": code, "project": project,
                    "prompt_id": e.prompt_id, "reason": reason }),
        );
        let line = match reason {
            None => {
                let what = if e.answer.as_deref() == Some("yes") {
                    "Yes (allowed once)"
                } else {
                    "No (Escape)"
                };
                format!("[crew] answered {code}: pressed {what} on {project}'s lead's permission prompt.")
            }
            Some(r) => format!(
                "[crew] not answered {code} ({project}'s permission prompt): {r}. Tell the user \
                 in one line; they can answer in the lead's window."
            ),
        };
        let mut out = Vec::new();
        self.tell_manager(KIND, &line, &mut out);
        format!("relay: {}", line.trim_start_matches("[crew] "))
    }
}
