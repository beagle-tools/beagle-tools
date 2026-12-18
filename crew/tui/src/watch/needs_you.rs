//! "Needs you" nudges for the manager: when a crew project's task becomes
//! `blocked` (scout's `blocked` event), the watcher types one fixed line
//! into the manager's pane, so the manager tells the user right away
//! instead of waiting to be asked.
//!
//! ```text
//! scout `blocked` event (a lead's project) ──▶ new (project, task, time)?
//!     └▶ pending ──▶ manager alive, input box empty? ──▶ one line typed
//!                    busy (user typing, a dialog) ──▶ held, retried
//!                    no manager ──▶ dropped
//! ```
//!
//! - **Once per block**: a block is its project, task and block time; a
//!   block seen once is never nudged again (the spool cursor already
//!   keeps events from being read twice; this also covers a re-read).
//! - **One line a round**: one block gives `[crew] needs you: <project>
//!   <task>: <question> (window "<window>")`; several at once give one
//!   summary line pointing at `/crew-status`.
//! - **Sanitised**: the question is the lead's text, made one clean line
//!   (`names::clean`) and cut short. The manager's prompt says it is data.
//! - **No push**: scout's own "Needs you" banner and phone push already
//!   cover every block; crew adds none, so there is never a duplicate.

use std::collections::{BTreeSet, VecDeque};

use beagle_utils::events::Record;

use crate::lead::manager::Told;
use crate::lead::Crew;
use crate::names;

/// Scout's event kind for a task blocked on the user.
pub const BLOCKED: &str = "blocked";

/// The `nudge.sent` kind in the audit log.
pub const KIND: &str = "needs_you";

/// How many blocks a summary line names before `and N more`.
const SUMMARY_NAMES: usize = 5;

/// The longest question crew passes on.
const MAX_QUESTION: usize = 200;

/// How many blocks are remembered (oldest forgotten first).
const REMEMBER: usize = 512;

/// How long a nudge waits for a busy manager before it is dropped
/// (`waiting_on_you` and scout's push still have it), in seconds.
pub const HOLD_FOR: i64 = 600;

/// One block to tell the manager about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The scout project.
    pub project: String,
    /// The task id (`NN-slug`).
    pub task: String,
    /// The question, clean.
    pub question: String,
}

/// Blocks seen, and the ones not yet told.
#[derive(Debug, Default)]
pub struct NeedsYou {
    seen: BTreeSet<(String, String, String)>,
    order: VecDeque<(String, String, String)>,
    pending: Vec<Block>,
    /// When the oldest pending block arrived (Unix seconds).
    since: Option<i64>,
}

impl NeedsYou {
    /// Notes `event` if it is a new block in one of `leads`' projects.
    pub fn note(&mut self, event: &Record, leads: &BTreeSet<String>, now: i64) {
        if event.kind != BLOCKED || !leads.contains(&event.project) {
            return;
        }
        let Some(task) = event.task.as_deref() else {
            return;
        };
        let key = (event.project.clone(), task.to_owned(), event.time.clone());
        if !self.seen.insert(key.clone()) {
            return;
        }
        self.order.push_back(key);
        while self.order.len() > REMEMBER {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        let question = if event.body.trim().is_empty() {
            "(no question given)".to_owned()
        } else {
            names::clean(&event.body, MAX_QUESTION)
        };
        self.pending.push(Block {
            project: names::clean(&event.project, 80),
            task: names::clean(task, 80),
            question,
        });
        self.since.get_or_insert(now);
    }

    /// Whether any block is waiting to be told.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Tells the manager about every pending block in one line. Returns
    /// lines for the watcher's log.
    pub fn flush(&mut self, crew: &Crew<'_>, now: i64) -> Vec<String> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let line = self.line(crew);
        let mut log = Vec::new();
        match crew.tell_manager(KIND, &line, &mut log) {
            Told::Sent => {
                log.push(format!("needs you: told the manager ({})", self.names()));
                self.clear();
            }
            // Nothing to tell: scout's push and `waiting_on_you` have it.
            Told::Absent => self.clear(),
            Told::Busy if now - self.since.unwrap_or(now) >= HOLD_FOR => {
                log.push(format!(
                    "needs you: the manager's input box stayed busy, not told ({}); scout's \
                     push has it",
                    self.names()
                ));
                self.clear();
            }
            Told::Busy => {}
        }
        log
    }

    fn clear(&mut self) {
        self.pending.clear();
        self.since = None;
    }

    /// `alpha 04-ask, beta 02-merge`.
    fn names(&self) -> String {
        self.pending
            .iter()
            .map(|b| format!("{} {}", b.project, b.task))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The line for the manager's pane.
    pub fn line(&self, crew: &Crew<'_>) -> String {
        match self.pending.as_slice() {
            [one] => {
                let window = window(crew, &one.project);
                let (tag, answer) = code_of(crew, one).map_or_else(Default::default, |c| {
                    (
                        format!(" [{c}]"),
                        format!(
                            ", with its code. They answer here in plain words (\"yes\") or with \
                             {c}; crew relays it"
                        ),
                    )
                });
                format!(
                    "[crew] needs you{tag}: {} {}: {} ({window}). Tell the user now, in one \
                     line{answer}.",
                    one.project, one.task, one.question
                )
            }
            many => {
                let mut named: Vec<String> = many
                    .iter()
                    .take(SUMMARY_NAMES)
                    .map(|b| format!("{} {}", b.project, b.task))
                    .collect();
                if many.len() > SUMMARY_NAMES {
                    named.push(format!("and {} more", many.len() - SUMMARY_NAMES));
                }
                format!(
                    "[crew] needs you: {} tasks blocked: {}. Run `beagle crew --json` and tell \
                     the user now, one line each with its code (they answer here in plain \
                     words, \"yes to 17\", or with the code) and window (/crew-status has the \
                     full view).",
                    many.len(),
                    named.join(", ")
                )
            }
        }
    }
}

/// The code of `block` (`crate::relay`), from scout's block time.
fn code_of(crew: &Crew<'_>, block: &Block) -> Option<String> {
    let rows = crew.scout.list().ok()?;
    crate::relay::open_blocks(&rows)
        .into_iter()
        .find(|b| b.project == block.project && b.task == block.task)
        .map(|b| b.code)
}

/// Where the user answers `project`'s block: its lead's window.
fn window(crew: &Crew<'_>, project: &str) -> String {
    match crew.state.read_lead(project) {
        Ok(Some(rec)) if !rec.window_label.is_empty() => format!(
            "window \"{}{}{}\"",
            crew.rex_label,
            names::SEPARATOR,
            names::clean(&rec.window_label, 80)
        ),
        _ => format!("`beagle crew lead {project}` opens its window"),
    }
}
