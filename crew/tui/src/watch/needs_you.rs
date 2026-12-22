//! "Needs you" nudges for the manager: when a crew project's task becomes
//! `blocked` (scout's `blocked` event), the watcher types one fixed line
//! into the manager's pane listing every block that waits on the user, so
//! the manager asks the user once, in one message, instead of once per
//! block or only when asked.
//!
//! ```text
//! scout `blocked` event (a lead's project) ──▶ new (project, task, time)?
//!     └▶ pending ──▶ manager alive, input box empty?
//!                      ──▶ one line: every open block (scout list, codes,
//!                          questions from log.md), the new ones marked
//!                    busy (user typing, a dialog) ──▶ held, retried
//!                    no manager ──▶ dropped
//! ```
//!
//! - **Once per block**: a block is its project, task and block time; a
//!   block seen once is never nudged again (the spool cursor already
//!   keeps events from being read twice; this also covers a re-read).
//! - **One line, every open block**: `[crew] needs you: <n> blocks wait
//!   on the user (<k> new): new: <project> <task> "<title>": <question>
//!   [<code>]; …`. A new block while an earlier batch is unanswered lists
//!   them all again, so the user always answers one complete list.
//! - **Sanitised**: questions and titles are the lead's text, made one
//!   clean line (`names::clean`) and cut short. The manager's prompt says
//!   they are data.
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

/// How many blocks the line lists before `and N more`.
const LIST_MAX: usize = 8;

/// The longest question crew keeps.
const MAX_QUESTION: usize = 200;

/// The longest question one block gets in the line.
const ITEM_QUESTION: usize = 160;

/// The longest line: eight blocks and the instructions.
pub const MAX_TEXT: usize = 3600;

/// A block whose lead gave no question.
const NO_QUESTION: &str = "(no question given)";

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
            NO_QUESTION.to_owned()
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

    /// Tells the manager, in one line, every open block that waits on
    /// the user in `leads`' projects, the new ones marked. Returns lines
    /// for the watcher's log.
    pub fn flush(&mut self, crew: &Crew<'_>, leads: &BTreeSet<String>, now: i64) -> Vec<String> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let Some(line) = self.line(crew, leads) else {
            // Every new block ended before it was told: nothing to ask.
            self.clear();
            return Vec::new();
        };
        let mut log = Vec::new();
        match crew.tell_manager_text(KIND, &line, MAX_TEXT, &mut log) {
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

    /// The line for the manager's pane: every open block, new ones first;
    /// `None` when no new block is still open.
    pub fn line(&self, crew: &Crew<'_>, leads: &BTreeSet<String>) -> Option<String> {
        let asks = self.asks(crew, leads);
        let new = asks.iter().filter(|a| a.new).count();
        if new == 0 {
            return None;
        }
        let mut items: Vec<String> = asks.iter().take(LIST_MAX).map(|a| a.item(crew)).collect();
        if asks.len() > LIST_MAX {
            items.push(format!(
                "and {} more (`beagle crew --json` has them all)",
                asks.len() - LIST_MAX
            ));
        }
        let head = match asks.len() {
            1 => "1 block waits on the user".to_owned(),
            n => format!("{n} blocks wait on the user ({new} new)"),
        };
        let codes: Vec<String> = asks
            .iter()
            .filter_map(|a| a.code.as_deref())
            .map(|c| format!("{c} <answer>"))
            .collect();
        let codes = if codes.is_empty() {
            String::new()
        } else {
            format!(", as \"Answer with: {}\"", codes.join(", "))
        };
        Some(format!(
            "[crew] needs you: {head}: {}. Ask the user once, in one message: one plain line \
             per block (project, task, question), the codes at the end{codes}. Never one \
             message per block. They answer here in plain words or with the codes; crew relays \
             each.",
            items.join("; ")
        ))
    }

    /// Every open block in `leads`' projects (scout's list, with codes and
    /// the questions from the logs), then any new block scout doesn't show
    /// yet (no code); new ones first. A new block scout shows unblocked is
    /// left out: it already ended.
    fn asks(&self, crew: &Crew<'_>, leads: &BTreeSet<String>) -> Vec<Ask> {
        let rows = crew.scout.list().unwrap_or_default();
        let is_new = |p: &str, t: &str| self.pending.iter().find(|b| b.project == p && b.task == t);
        let mut asks: Vec<Ask> = crate::relay::open_blocks(&rows)
            .into_iter()
            .filter(|b| leads.contains(&b.project))
            .map(|b| {
                let (question, title) = rows
                    .iter()
                    .find(|r| r.id == b.project)
                    .map(|r| crate::status::block_text(r, &b.task))
                    .unwrap_or_default();
                let pending = is_new(&b.project, &b.task);
                let question = match (question.trim(), pending) {
                    ("", Some(p)) => p.question.clone(),
                    ("", None) => NO_QUESTION.to_owned(),
                    (q, _) => names::clean(q, MAX_QUESTION),
                };
                Ask {
                    new: pending.is_some(),
                    title: names::clean(&title, 80),
                    question,
                    code: Some(b.code),
                    project: b.project,
                    task: b.task,
                }
            })
            .collect();
        for b in &self.pending {
            let shown = asks
                .iter()
                .any(|a| a.project == b.project && a.task == b.task);
            let ended = rows
                .iter()
                .any(|r| r.id == b.project && !r.blocked.contains(&b.task));
            if !shown && !ended {
                asks.push(Ask {
                    new: true,
                    title: String::new(),
                    question: b.question.clone(),
                    code: None,
                    project: b.project.clone(),
                    task: b.task.clone(),
                });
            }
        }
        asks.sort_by_key(|a| !a.new);
        asks
    }
}

/// One block in the manager's line.
struct Ask {
    project: String,
    task: String,
    title: String,
    question: String,
    code: Option<String>,
    new: bool,
}

impl Ask {
    /// `new: alpha 03-add-retry "Add retry": merge PR #12? [k3f7]`; a block
    /// with no code names its window instead.
    fn item(&self, crew: &Crew<'_>) -> String {
        let new = if self.new { "new: " } else { "" };
        let title = if self.title.is_empty() {
            String::new()
        } else {
            format!(" \"{}\"", self.title)
        };
        let question = names::clean(&self.question, ITEM_QUESTION);
        let tail = self.code.as_ref().map_or_else(
            || format!("({})", window(crew, &self.project)),
            |c| format!("[{c}]"),
        );
        format!(
            "{new}{} {}{title}: {question} {tail}",
            self.project, self.task
        )
    }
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
