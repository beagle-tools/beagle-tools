//! Status reports for the manager: when a lead's task closes or goes
//! waiting, and when a lead sits idle with work left, the watcher types one
//! `[crew] status:` line into the manager's pane, so nothing waits
//! unnoticed (scout's `blocked` is `needs_you`'s, not this).
//!
//! ```text
//! every live check: scout list (lead projects) ──▶ compare with last time
//!     a task left working|waiting|blocked and tasks_closed grew ──▶ "<p> <task> done (n/m)"
//!     a task newly waiting ──▶ "<p> <task> waiting"
//!     lead alive, idle ≥ IDLE_AFTER, open tasks, none blocked ──▶ "<p>'s lead idle …"
//!     a waiting task's `PR #n` merged or green (pr_state.rs) ──▶ "<p> <task>: PR #n is …"
//! ──▶ one line, typed when the manager's input box is empty (held up to
//!     needs_you::HOLD_FOR, then dropped: scout has it all)
//! ```
//!
//! The first look only learns how things stand. An idle stretch is told
//! once (keyed by when it began).

use std::collections::{BTreeMap, BTreeSet};

use super::needs_you::HOLD_FOR;
use super::pr_state::PrStates;
use crate::lead::manager::Told;
use crate::lead::Crew;
use crate::names;
use crate::ports::ScoutRow;

/// How long a lead may sit idle with work left before the manager hears.
pub const IDLE_AFTER: i64 = 15 * 60;

/// The `nudge.sent` kind in the audit log.
pub const KIND: &str = "status";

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
        for row in rows
            .iter()
            .filter(|r| leads.contains(&r.id) && !r.is_closed())
        {
            self.note_idle(crew, row, now);
        }
        let (items, mut log) = self.prs.check(crew, rows, leads, now);
        for item in &items {
            self.add(now, item);
        }
        log.extend(self.flush(crew, now));
        log
    }

    fn note_idle(&mut self, crew: &Crew<'_>, row: &ScoutRow, now: i64) {
        let open = row.tasks_total.saturating_sub(row.tasks_closed);
        if open == 0 || !row.blocked.is_empty() {
            return;
        }
        let Ok(Some(rec)) = crew.state.read_lead(&row.id) else {
            return;
        };
        let Some(pid) = crew.alive(&rec) else {
            return;
        };
        let since = crew
            .host
            .presences()
            .into_iter()
            .find(|p| p.pid == pid)
            .and_then(|p| p.idle_since);
        let Some(since) = since.filter(|s| now - s >= IDLE_AFTER) else {
            return;
        };
        if self.idle_told.get(&row.id) == Some(&since) {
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
        let line = format!(
            "[crew] status: {}. Tell the user in one line; nudge an idle lead or check its PR.",
            self.pending.join("; ")
        );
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
