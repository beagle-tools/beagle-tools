//! The watcher's half of the relay: a pending answer in the ledger goes
//! into its lead's pane once every check holds.
//!
//! ```text
//! pending (hook) ──▶ the manager's transcript has that promptId with the same text?
//!                      no, past WAIT_TRANSCRIPT ──▶ refused (never really typed)
//!                      a peer message, meta or [crew …] line ──▶ refused at once
//!                ──▶ block still open with the same time, code not used yet?
//!                ──▶ lead alive, input box empty?   busy: stays pending
//!                      busy past WAIT_LEAD ──▶ manager told once: queued (ledger `queued`)
//!                      busy past WAIT_BUSY ──▶ refused
//!                ──▶ [crew relay <code>] …answer… typed ──▶ sent; manager told
//! pending dialog answer ──▶ the same first two checks, then `press.rs`
//! ```

use std::fmt::Write as _;

use serde_json::json;

use super::ledger::{self, Entry, Outcome, MAX_ANSWER};
use super::transcript::Turn;
use crate::lead::manager::{prompt_is_empty, Told};
use crate::lead::Crew;
use crate::state::rfc3339;

/// How long the hook's prompt may take to reach the transcript (seconds).
pub const WAIT_TRANSCRIPT: i64 = 60;

/// How long an answer waits for a busy lead before the manager hears
/// it is queued (seconds).
pub const WAIT_LEAD: i64 = 600;

/// The longest an answer waits for a busy lead (seconds): a day. The
/// block closing or the lead stopping refuses it sooner.
pub const WAIT_BUSY: i64 = 24 * 3600;

/// Why a prompt the user did not type is refused.
pub const NOT_TYPED: &str =
    "it was a message from another session or from crew, not typed by the user";

/// The `nudge.sent` kind for a relay.
pub const KIND: &str = "relay";

/// What to do with one pending answer now.
pub(super) enum Step {
    /// Not yet: look again later.
    Wait,
    /// Not yet, and the lead has been busy past [`WAIT_LEAD`]: the
    /// manager hears once that the answer is queued.
    Busy,
    /// Give up, for this reason.
    Refuse(String),
    /// Send (or press) it now.
    Send,
}

/// The line typed into the lead's pane for `e` (whose project, task and
/// answer are set), with the user's whole message after it when it was
/// more than this answer.
pub fn relay_line(e: &Entry) -> String {
    let mut line = format!(
        "[crew relay {}] The user answered your block on {} in the manager chat: \"{}\"",
        e.code.as_deref().unwrap_or_default(),
        e.task.as_deref().unwrap_or_default(),
        e.answer.as_deref().unwrap_or_default()
    );
    if let Some(m) = &e.message {
        let _ = write!(line, " (their whole message: \"{m}\")");
    }
    line
}

impl Crew<'_> {
    /// Relays every pending answer that is ready and refuses the ones
    /// that can't be. Lines for the watcher's log, and whether any answer
    /// is still waiting.
    pub fn relay_pending(&self, now: i64) -> (Vec<String>, bool) {
        let entries = ledger::read(&self.state);
        let open = ledger::open_pending(&entries);
        if open.is_empty() {
            return (Vec::new(), false);
        }
        let rows = self.scout.list().unwrap_or_default();
        let blocks = super::open_blocks(&rows);
        let mut used: Vec<(Option<String>, Option<String>)> = entries
            .iter()
            .filter(|d| d.outcome == Outcome::Sent)
            .map(|d| (d.code.clone(), d.blocked_at.clone()))
            .collect();
        let (mut log, mut waiting) = (Vec::new(), false);
        for e in open {
            let key = (e.code.clone(), e.blocked_at.clone());
            let step = if used.contains(&key) {
                Step::Refuse("its code was already used".to_owned())
            } else if e.dialog {
                self.dialog_step(e, now)
            } else {
                self.relay_step(e, &blocks, now)
            };
            match step {
                Step::Wait => waiting = true,
                Step::Busy => {
                    waiting = true;
                    let told = entries.iter().any(|d| {
                        d.outcome == Outcome::Queued
                            && d.prompt_id == e.prompt_id
                            && d.code == e.code
                    });
                    if !told {
                        log.extend(self.tell_queued(e));
                    }
                }
                Step::Refuse(reason) if e.dialog => {
                    log.push(self.finish_dialog(e, Outcome::Refused, Some(&reason)));
                }
                Step::Refuse(reason) => log.push(self.finish(e, Outcome::Refused, Some(&reason))),
                Step::Send => {
                    let (line, sent) = if e.dialog {
                        self.press(e)
                    } else {
                        self.send(e)
                    };
                    if sent {
                        used.push(key);
                    }
                    log.push(line);
                }
            }
        }
        (log, waiting)
    }

    fn relay_step(&self, e: &Entry, blocks: &[super::OpenBlock], now: i64) -> Step {
        let age = now - e.unix;
        let (Some(project), Some(answer)) = (e.project.as_deref(), e.answer.as_deref()) else {
            return Step::Refuse("the ledger line is incomplete".to_owned());
        };
        let long = |t: &str| t.chars().count() > MAX_ANSWER;
        if long(answer) || e.message.as_deref().is_some_and(long) {
            return Step::Refuse("the answer is too long".to_owned());
        }
        if let Some(step) = self.typed_by_user(e, now) {
            return step;
        }
        let still_open = blocks.iter().any(|b| {
            Some(b.code.as_str()) == e.code.as_deref()
                && b.project == project
                && Some(&b.task) == e.task.as_ref()
                && Some(&b.at) == e.blocked_at.as_ref()
        });
        if !still_open {
            return Step::Refuse("the block is no longer open".to_owned());
        }
        let Some(rec) = self.state.read_lead(project).ok().flatten() else {
            return Step::Refuse(format!("{project} has no lead"));
        };
        if self.alive(&rec).is_none() {
            return Step::Refuse(format!(
                "{project}'s lead is not running (`beagle crew lead {project}`)"
            ));
        }
        let screen = self
            .rex
            .capture(&rec.rex.session_id, &rec.rex.block_id)
            .unwrap_or_default();
        if prompt_is_empty(&screen) {
            Step::Send
        } else if age > WAIT_BUSY {
            Step::Refuse(format!(
                "it waited {} h for {project}'s lead to be free",
                WAIT_BUSY / 3600
            ))
        } else if age > WAIT_LEAD {
            Step::Busy
        } else {
            Step::Wait
        }
    }

    /// Tells the manager, once, that `e` waits for its busy lead, and
    /// writes a `queued` ledger line so a restarted watcher doesn't tell
    /// it again. A busy or absent manager is tried again next round.
    fn tell_queued(&self, e: &Entry) -> Option<String> {
        let (project, task) = (
            e.project.as_deref().unwrap_or_default(),
            e.task.as_deref().unwrap_or_default(),
        );
        let code = e.code.as_deref().unwrap_or_default();
        let line = format!(
            "[crew] queued {code}: {project} {task} is busy; crew gives it the user's answer as \
             soon as it is free. Nothing for the user to do."
        );
        let mut out = Vec::new();
        if self.tell_manager(KIND, &line, &mut out) != Told::Sent {
            return None;
        }
        let now = self.host.now();
        let queued = Entry {
            at: rfc3339(now),
            unix: now,
            outcome: Outcome::Queued,
            answer: None,
            message: None,
            reason: Some("the lead is busy".to_owned()),
            ..e.clone()
        };
        if let Err(err) = ledger::append(&self.state, &queued) {
            eprintln!("beagle crew: warning: relay ledger: {err}");
        }
        self.audit(
            "relay.queued",
            project,
            Some(&e.session_id),
            "ok",
            json!({ "code": code, "task": task, "prompt_id": e.prompt_id }),
        );
        Some(format!("relay: {}", line.trim_start_matches("[crew] ")))
    }

    /// `None` when the user really typed `e` in the manager chat, else
    /// what to do: the ledger is a file, so a line written past the hook
    /// could name any session's transcript, and only the manager's own
    /// counts, with the hook's exact text, on a line the user typed (not
    /// another session's message or crew's own line).
    pub(super) fn typed_by_user(&self, e: &Entry, now: i64) -> Option<Step> {
        let manager = self.state.read_manager().ok().flatten();
        if manager.is_none_or(|m| m.session_id != e.session_id) {
            return Some(Step::Refuse(
                "it was not typed in the manager's session".to_owned(),
            ));
        }
        match self.host.user_turn(&e.session_id, &e.prompt_id) {
            // Another session's message or crew's own line: refused at
            // once, it will never become the user's typing.
            Some(Turn::NotTyped) => Some(Step::Refuse(NOT_TYPED.to_owned())),
            None if now - e.unix > WAIT_TRANSCRIPT => Some(Step::Refuse(
                "the prompt never reached the manager's transcript".to_owned(),
            )),
            None => Some(Step::Wait),
            Some(Turn::Typed(text)) if crate::prompts::sha256_hex(&text) != e.sha256 => Some(
                Step::Refuse("the transcript's prompt differs from the hook's".to_owned()),
            ),
            Some(Turn::Typed(_)) => None,
        }
    }

    /// Types `e` into its lead's pane: a log line, and whether it was sent.
    fn send(&self, e: &Entry) -> (String, bool) {
        let project = e.project.as_deref().unwrap_or_default();
        let Some(rec) = self.state.read_lead(project).ok().flatten() else {
            let why = format!("{project} has no lead");
            return (self.finish(e, Outcome::Refused, Some(&why)), false);
        };
        let mut warnings = Vec::new();
        let max = 2 * MAX_ANSWER + 300;
        if self.type_text(&rec, KIND, &relay_line(e), max, &mut warnings) {
            (self.finish(e, Outcome::Sent, None), true)
        } else {
            let why = format!("typing failed: {}", warnings.join("; "));
            (self.finish(e, Outcome::Refused, Some(&why)), false)
        }
    }

    /// Writes the closing ledger line for `e`, audits it, tells the
    /// manager, and returns a line for the watcher's log.
    fn finish(&self, e: &Entry, outcome: Outcome, reason: Option<&str>) -> String {
        let now = self.host.now();
        let done = Entry {
            at: rfc3339(now),
            unix: now,
            outcome,
            answer: if outcome == Outcome::Sent {
                e.answer.clone()
            } else {
                None
            },
            message: if outcome == Outcome::Sent {
                e.message.clone()
            } else {
                None
            },
            reason: reason.map(str::to_owned),
            ..e.clone()
        };
        if let Err(err) = ledger::append(&self.state, &done) {
            eprintln!("beagle crew: warning: relay ledger: {err}");
        }
        let (project, task) = (
            e.project.as_deref().unwrap_or_default(),
            e.task.as_deref().unwrap_or_default(),
        );
        let code = e.code.as_deref().unwrap_or_default();
        let sent = outcome == Outcome::Sent;
        self.audit(
            if sent { "relay.sent" } else { "relay.refused" },
            project,
            Some(&e.session_id),
            if sent { "ok" } else { "refused" },
            json!({ "code": code, "task": task, "prompt_id": e.prompt_id,
                    "sha256": e.sha256, "reason": reason }),
        );
        let line = match reason {
            None => {
                format!("[crew] relayed {code} to {project} {task}: the lead has the user's words.")
            }
            Some(r) => format!(
                "[crew] not relayed {code} ({project} {task}): {r}. Tell the user in one line."
            ),
        };
        let mut out = Vec::new();
        self.tell_manager(KIND, &line, &mut out);
        format!("relay: {}", line.trim_start_matches("[crew] "))
    }
}
