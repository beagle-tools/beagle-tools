//! Leads stuck on a screen nobody sees (`relay::stuck`: a login, auth,
//! usage-limit or overload message), for the manager. Crew only tells:
//! it never presses a key or types in these panes.
//!
//! ```text
//! every live check: each running lead's pane (captured by relay::dialogs)
//!   ──▶ stuck::find ──▶ same kind and line as the last check?
//!       ──▶ manager told once per stretch (held while it is busy, up to
//!           needs_you::HOLD_FOR):
//!           [crew] needs you: <project>'s lead is stuck: <line>. <what to do>
//!   another line, or none ──▶ forgotten (a new stretch starts over)
//! ```
//!
//! Seeing it twice keeps a screen caught mid-redraw, or an error the lead
//! is about to retry past, from reaching the manager.

use std::collections::BTreeMap;

use super::stuck::{self, Stuck};
use crate::lead::manager::Told;
use crate::lead::Crew;
use crate::names;
use crate::watch::needs_you::HOLD_FOR;

/// The `nudge.sent` kind in the audit log.
pub const KIND: &str = "stuck";

/// One lead's stuck screen as last seen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    stuck: Stuck,
    /// When it was first seen a second time in a row: from then on the
    /// manager is to hear it.
    due: Option<i64>,
    /// Whether this stretch is done (told, no manager, or given up).
    told: bool,
}

/// The line that tells the manager `project`'s lead is stuck.
pub fn line(project: &str, stuck: &Stuck) -> String {
    format!(
        "[crew] needs you: {}'s lead is stuck: {}. {}",
        names::clean(project, 80),
        stuck.line.trim_end_matches('.'),
        stuck.kind.what_to_do(project)
    )
}

/// The stuck screen each lead showed at the last check.
#[derive(Debug, Default)]
pub struct StuckScreens {
    seen: BTreeMap<String, Seen>,
}

impl StuckScreens {
    /// Reads `screens` (each running lead's pane, by project), tells the
    /// manager about a stuck screen seen twice in a row, and forgets the
    /// ones gone. Lines for the watcher's log.
    pub fn check(
        &mut self,
        crew: &Crew<'_>,
        screens: &BTreeMap<&String, String>,
        now: i64,
    ) -> Vec<String> {
        let mut log = Vec::new();
        let mut next = BTreeMap::new();
        for (project, screen) in screens {
            let Some(stuck) = stuck::find(screen) else {
                continue;
            };
            let seen = match self.seen.remove(*project) {
                Some(mut s) if s.stuck == stuck => {
                    s.due.get_or_insert(now);
                    s
                }
                _ => Seen {
                    stuck,
                    due: None,
                    told: false,
                },
            };
            next.insert((*project).clone(), seen);
        }
        for (project, s) in &self.seen {
            if s.told {
                log.push(format!("stuck: {project}'s lead moved on"));
            }
        }
        for (project, s) in &mut next {
            let Some(due) = s.due.filter(|_| !s.told) else {
                continue;
            };
            match crew.tell_manager(KIND, &line(project, &s.stuck), &mut log) {
                Told::Sent => {
                    log.push(format!(
                        "stuck: told the manager {project}'s lead is stuck ({})",
                        s.stuck.kind.as_str()
                    ));
                    s.told = true;
                }
                Told::Absent => s.told = true,
                Told::Busy if now - due >= HOLD_FOR => {
                    log.push(format!(
                        "stuck: the manager's input box stayed busy, not told ({project})"
                    ));
                    s.told = true;
                }
                Told::Busy => {}
            }
        }
        self.seen = next;
        log
    }
}
