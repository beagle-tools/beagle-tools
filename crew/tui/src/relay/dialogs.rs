//! Permission prompts in leads' panes, for the manager: when a lead's
//! Claude Code asks to run something, the manager hears it with a code,
//! and the user answers `<code> yes` or `<code> no` in the manager chat
//! (`relay::press` does the pressing).
//!
//! ```text
//! every live check: each running lead ──▶ capture its pane ──▶ dialog::find
//!   same fingerprint as the last check ──▶ open: code_for(project, "dialog", fingerprint)
//!     ──▶ <state>/relay/dialogs.json ──▶ manager told once (held while it is busy):
//!         [crew] needs you [<code>]: <project>'s lead asks permission: <summary>. …
//!   gone, or another prompt ──▶ dropped from dialogs.json (its code dies)
//! ```
//!
//! Seeing a prompt twice keeps a screen caught mid-redraw from becoming a
//! code. The file is what the hook reads to know a dialog code. The same
//! captures go to `stuck_watch` (a lead stuck on a login, limit or
//! overload screen).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::dialog::{self, Prompt};
use super::stuck_watch::StuckScreens;
use crate::lead::manager::Told;
use crate::lead::Crew;
use crate::names;
use crate::state::{rfc3339, StateDir};

/// The `nudge.sent` kind in the audit log.
pub const KIND: &str = "dialog";

/// The `task` a dialog's code is made with ([`super::code_for`]).
pub const TASK: &str = "dialog";

/// The longest summary the manager's line carries (its line is at most
/// `lead::pane::MAX_LINE`).
const LINE_SUMMARY: usize = 180;

/// One open permission prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenDialog {
    /// Its code, `k3f7`.
    pub code: String,
    /// The lead's project.
    pub project: String,
    /// The prompt's fingerprint ([`Prompt::fingerprint`]).
    pub fingerprint: String,
    /// What it asks, one clean line.
    pub summary: String,
    /// When it was first seen (RFC 3339): a prompt that closes and comes
    /// back is a new one, whose answer is not a replay.
    pub first_seen: String,
    /// Whether the manager has been told.
    #[serde(default)]
    pub told: bool,
}

/// `<state>/relay/dialogs.json`.
pub fn path(state: &StateDir) -> PathBuf {
    state.root().join("relay").join("dialogs.json")
}

/// Every open dialog (none when the file is missing or unreadable).
pub fn read(state: &StateDir) -> Vec<OpenDialog> {
    std::fs::read_to_string(path(state))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Replaces the file with `open`, atomically (mode 0600), under the
/// `relay` lock.
fn write(state: &StateDir, open: &[OpenDialog]) -> Result<(), String> {
    let _lock = state
        .lock("relay")
        .map_err(|e| format!("relay lock: {e}"))?;
    let dir = state
        .dir("relay")
        .map_err(|e| format!("relay folder: {e}"))?;
    let text = serde_json::to_string_pretty(open).map_err(|e| e.to_string())?;
    beagle_utils::fs::write_atomic_with_mode(dir.join("dialogs.json"), text.as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", path(state).display()))
}

/// The line that tells the manager about `d`.
pub fn line(d: &OpenDialog) -> String {
    format!(
        "[crew] needs you [{code}]: {}'s lead asks permission: {}. Answer here with \
         \"{code} yes\" or \"{code} no\"; crew presses it only on that same prompt.",
        d.project,
        names::clean(&d.summary, LINE_SUMMARY),
        code = d.code
    )
}

/// The prompt each lead showed at the last check, and its stuck screens.
#[derive(Debug, Default)]
pub struct Dialogs {
    last: BTreeMap<String, String>,
    stuck: StuckScreens,
}

impl Dialogs {
    /// Looks at every running lead in `leads`, records the prompts seen
    /// twice, drops the ones gone, and tells the manager about new ones;
    /// then the stuck screens. Lines for the watcher's log.
    pub fn check(&mut self, crew: &Crew<'_>, leads: &BTreeSet<String>, now: i64) -> Vec<String> {
        let mut log = Vec::new();
        let screens: BTreeMap<&String, String> = leads
            .iter()
            .filter_map(|p| Some((p, screen_of(crew, p)?)))
            .collect();
        let on_screen: BTreeMap<&String, Prompt> = screens
            .iter()
            .filter_map(|(p, s)| Some((*p, dialog::find(s)?)))
            .collect();
        let before = read(&crew.state);
        let mut open = before.clone();
        open.retain(|d| {
            let still = on_screen
                .get(&d.project)
                .is_some_and(|p| p.fingerprint == d.fingerprint);
            if !still {
                log.push(format!("dialog: {} {} closed", d.project, d.code));
            }
            still
        });
        for (project, p) in &on_screen {
            let known = open.iter().any(|d| &d.project == *project);
            if known || self.last.get(*project) != Some(&p.fingerprint) {
                continue;
            }
            let code = super::code_for(project, TASK, &p.fingerprint);
            log.push(format!("dialog: {project}'s lead asks permission [{code}]"));
            open.push(OpenDialog {
                code,
                project: (*project).clone(),
                fingerprint: p.fingerprint.clone(),
                summary: p.summary.clone(),
                first_seen: rfc3339(now),
                told: false,
            });
        }
        self.last = on_screen
            .into_iter()
            .map(|(p, prompt)| (p.clone(), prompt.fingerprint))
            .collect();
        for d in open.iter_mut().filter(|d| !d.told) {
            if crew.tell_manager(KIND, &line(d), &mut log) == Told::Sent {
                log.push(format!(
                    "dialog: told the manager about {} {}",
                    d.project, d.code
                ));
                d.told = true;
            }
        }
        if open != before {
            if let Err(e) = write(&crew.state, &open) {
                log.push(format!("dialog: {e}"));
            }
        }
        log.extend(self.stuck.check(crew, &screens, now));
        log
    }
}

/// What `project`'s running lead's pane shows, if it is running.
fn screen_of(crew: &Crew<'_>, project: &str) -> Option<String> {
    let rec = crew.state.read_lead(project).ok().flatten()?;
    crew.alive(&rec)?;
    crew.rex
        .capture(&rec.rex.session_id, &rec.rex.block_id)
        .ok()
}
