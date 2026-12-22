//! Status reports for the manager: when a lead's task closes or goes
//! waiting, and when a lead sits idle with work left, the watcher types one
//! `[crew] status:` line into the manager's pane, so nothing waits
//! unnoticed (scout's `blocked` is `needs_you`'s, not this). A lead idle
//! with every task closed in a project still open is asked to finish it.
//!
//! ```text
//! every live check: scout list (lead projects) ──▶ compare with last time
//!     a task left working|waiting|blocked and tasks_closed grew ──▶ "<p> <task> done (n/m)"
//!     a task newly waiting ──▶ "<p> <task> waiting"
//!     lead alive, idle ≥ IDLE_AFTER, open tasks, none blocked ──▶ "<p>'s lead idle …"
//!     lead alive, idle ≥ IDLE_AFTER, every task closed, its input box empty
//!         ──▶ finish_text typed into its pane ──▶ "<p>'s lead is idle with every task closed …"
//!     a waiting task's `PR #n` merged or green (pr_state.rs) ──▶ "<p> <task>: PR #n is …"
//! ──▶ one line, typed when the manager's input box is empty (held up to
//!     needs_you::HOLD_FOR, then dropped: scout has it all)
//! ```
//!
//! The line is the manager's own work list: it checks the PR or gives the
//! idle lead its next task, and tells the user nothing (only a finished
//! project, `lead/retire.rs`, reaches them). The first look only learns
//! how things stand. An idle stretch is told once (keyed by when it
//! began), and not while a user's answer waits to be relayed to that lead
//! (`relay::ledger::pending_for`): the answer is its next turn.

use std::collections::{BTreeMap, BTreeSet};

use super::needs_you::HOLD_FOR;
use super::pr_state::PrStates;
use crate::lead::manager::{prompt_is_empty, Told};
use crate::lead::Crew;
use crate::names;
use crate::ports::ScoutRow;
use crate::state::LeadRecord;

/// How long a lead may sit idle with work left before the manager hears.
pub const IDLE_AFTER: i64 = 15 * 60;

/// The `nudge.sent` kind in the audit log.
pub const KIND: &str = "status";

/// Typed into the pane of a lead idle with every task closed in a project
/// still open (`nudge.sent` kind `finish`).
pub fn finish_text(project: &str) -> String {
    format!(
        "[crew] Every task in {project} is closed. If its goal is met, finish the project \
         (see \"Finishing the project\"); else add the next task and start it."
    )
}

/// The status line for the manager's pane: routine work it handles
/// itself, never forwarded to the user.
pub fn status_text(items: &str) -> String {
    format!(
        "[crew] status: {items}. Handle these yourself (check a waiting PR, give an idle lead \
         its next task with a [crew req]); tell the user nothing about them."
    )
}

/// One project as last seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Seen {
    open: BTreeSet<String>,
    waiting: BTreeSet<String>,
    closed: u64,
}

/// What the manager has been told, and what waits to be told.
#[derive(Debug, Default)]
pub struct Reports {
    seen: Option<BTreeMap<String, Seen>>,
    idle_told: BTreeMap<String, i64>,
    pending: Vec<String>,
    since: Option<i64>,
    prs: PrStates,
}

impl Reports {
    /// Compares scout's `rows` for `leads` with last time and notes what
    /// to tell; then tries to tell it.
    pub fn check(
        &mut self,
        crew: &Crew<'_>,
        rows: &[ScoutRow],
        leads: &BTreeSet<String>,
        now: i64,
    ) -> Vec<String> {
        let now_seen: BTreeMap<String, Seen> = rows
            .iter()
            .filter(|r| leads.contains(&r.id))
            .map(|r| (r.id.clone(), seen(r)))
            .collect();
        if let Some(before) = self.seen.take() {
            for (project, now_p) in &now_seen {
                let old = before.get(project).cloned().unwrap_or_default();
                let total = rows
                    .iter()
                    .find(|r| &r.id == project)
                    .map_or(0, |r| r.tasks_total);
                if now_p.closed > old.closed {
                    let gone: Vec<&String> = old.open.difference(&now_p.open).collect();
                    let which = gone.first().map_or("a task", |t| t.as_str());
                    self.add(
                        now,
                        &format!("{project} {which} done ({}/{total})", now_p.closed),
                    );
                }
                for task in now_p.waiting.difference(&old.waiting) {
                    self.add(now, &format!("{project} {task} waiting"));
                }
            }
        }
        self.seen = Some(now_seen);
        let mut log = Vec::new();
        for row in rows
            .iter()
            .filter(|r| leads.contains(&r.id) && !r.is_closed())
        {
            self.note_idle(crew, row, now, &mut log);
        }
        let (items, prs_log) = self.prs.check(crew, rows, leads, now);
        log.extend(prs_log);
        for item in &items {
            self.add(now, item);
        }
        log.extend(self.flush(crew, now));
        log
    }

    fn note_idle(&mut self, crew: &Crew<'_>, row: &ScoutRow, now: i64, log: &mut Vec<String>) {
        let open = row.open_tasks();
        if (open == 0 && !row.all_tasks_closed()) || !row.blocked.is_empty() {
            return;
        }
        let Some((rec, since)) = idle_lead(crew, &row.id, now) else {
            return;
        };
        // The user's answer is on its way to this lead: it has work, and
        // a line typed now could keep the answer out. Look again later.
        if crate::relay::ledger::pending_for(&crew.state, &row.id) {
            return;
        }
        if self.idle_told.get(&row.id) == Some(&since) {
            return;
        }
        if open == 0 {
            // Never type over a half-written input or a dialog: try again
            // on the next check.
            let screen = crew
                .rex
                .capture(&rec.rex.session_id, &rec.rex.block_id)
                .unwrap_or_default();
            if !prompt_is_empty(&screen) {
                return;
            }
            self.idle_told.insert(row.id.clone(), since);
            crew.type_line(&rec, "finish", &finish_text(&row.id), log);
            log.push(format!(
                "{}: idle with every task closed; asked the lead to finish the project",
                row.id
            ));
            self.add(
                now,
                &format!(
                    "{}'s lead is idle with every task closed; asked it to finish the project",
                    row.id
                ),
            );
            return;
        }
        self.idle_told.insert(row.id.clone(), since);
        let current = row
            .current_task()
            .map_or_else(String::new, |t| format!(", on {t}"));
        let mins = (now - since) / 60;
        self.add(
            now,
            &format!(
                "{}'s lead has been idle {mins} min with {open} open tasks{current}",
                row.id
            ),
        );
    }

    fn add(&mut self, now: i64, item: &str) {
        self.pending.push(names::clean(item, 160));
        self.since.get_or_insert(now);
    }

    /// Tells the manager every pending item in one line.
    fn flush(&mut self, crew: &Crew<'_>, now: i64) -> Vec<String> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let line = status_text(&self.pending.join("; "));
        let mut log = Vec::new();
        match crew.tell_manager(KIND, &line, &mut log) {
            Told::Sent => {
                log.push(format!(
                    "status: told the manager ({})",
                    self.pending.join("; ")
                ));
                self.clear();
            }
            Told::Absent => self.clear(),
            Told::Busy if now - self.since.unwrap_or(now) >= HOLD_FOR => self.clear(),
            Told::Busy => {}
        }
        log
    }

    fn clear(&mut self) {
        self.pending.clear();
        self.since = None;
    }
}

/// `project`'s lead record and when it went idle, when it runs and has
/// been idle at least [`IDLE_AFTER`].
fn idle_lead(crew: &Crew<'_>, project: &str, now: i64) -> Option<(LeadRecord, i64)> {
    let rec = crew.state.read_lead(project).ok().flatten()?;
    let pid = crew.alive(&rec)?;
    let since = crew
        .host
        .presences()
        .into_iter()
        .find(|p| p.pid == pid)
        .and_then(|p| p.idle_since)
        .filter(|s| now - s >= IDLE_AFTER)?;
    Some((rec, since))
}

fn seen(r: &ScoutRow) -> Seen {
    Seen {
        open: r
            .working
            .iter()
            .chain(&r.waiting)
            .chain(&r.blocked)
            .cloned()
            .collect(),
        waiting: r.waiting.iter().cloned().collect(),
        closed: r.tasks_closed,
    }
}
