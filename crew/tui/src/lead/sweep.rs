//! `beagle crew sweep`: every lead record checked against scout and the
//! machine (design "Lead lifecycle", Sweep). It retires leads of closed
//! projects (and cleans their clones), brings crashed leads back under the cap, removes stale
//! presence files of crew sessions, and reports what it may not touch:
//! records with no scout project, and live `lead-*`/`crew-*` sessions or
//! crew windows that no record knows. It never deletes scout data and
//! never kills a session it doesn't know.

use std::collections::BTreeSet;

use serde::Serialize;

use super::retire::Retire;
use super::upkeep::Recovery;
use super::Crew;
use crate::names;
use crate::state::LeadState;

/// How to sweep.
#[derive(Debug, Clone, Copy, Default)]
pub struct SweepOptions {
    /// Report what would happen; change nothing.
    pub dry_run: bool,
    /// Wait for a retiring lead's write-up (up to `retire_timeout`)
    /// instead of leaving it for the next sweep.
    pub wait: bool,
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The project, session or window it is about (`crew` for the sweep).
    pub subject: String,
    /// `alive`, `retired`, `retiring`, `resumed`, `dead`, `stopped`,
    /// `orphan`, `unknown_session`, `unknown_window`, `stale_presence`,
    /// `busy`, `would`, `error`, `stop`, `cleaned` (a closed project's
    /// clone or worktrees removed), `kept` (worktrees or a clone kept).
    pub kind: &'static str,
    /// What was found or done.
    pub detail: String,
}

fn finding(subject: &str, kind: &'static str, detail: impl Into<String>) -> Finding {
    Finding {
        subject: subject.to_owned(),
        kind,
        detail: detail.into(),
    }
}

impl Crew<'_> {
    /// Sweeps once and reports.
    pub fn sweep(&self, opts: SweepOptions) -> Vec<Finding> {
        let mut out = Vec::new();
        let latched = self.state.stop_latched();
        let dry = opts.dry_run || latched;
        if latched {
            out.push(finding(
                "crew",
                "stop",
                "the kill switch (STOP) is on: report only, nothing changed",
            ));
        }
        let mut sessions = BTreeSet::new();
        let mut windows = BTreeSet::new();
        // Projects with a record are handled here (retire cleans them).
        let handled = self.state.lead_projects();
        for project in handled.clone() {
            let rec = match self.state.read_lead(&project) {
                Ok(Some(rec)) => rec,
                Ok(None) => continue,
                Err(e) => {
                    out.push(finding(&project, "error", e));
                    continue;
                }
            };
            sessions.insert(rec.session_id.clone());
            sessions.extend(rec.previous_sessions.iter().cloned());
            out.push(self.sweep_lead(&project, rec.state, dry, opts.wait));
            // A resume opened a new window: know that one, not the old.
            if let Ok(Some(now)) = self.state.read_lead(&project) {
                windows.insert(now.rex.window_id);
            }
        }
        for (project, removed, detail) in self.sweep_clones(&handled, dry) {
            let kind = match (dry, removed) {
                (true, _) => "would",
                (false, true) => "cleaned",
                (false, false) => "kept",
            };
            out.push(finding(&project, kind, detail));
        }
        out.extend(self.sweep_manager(&mut sessions, &mut windows, dry));
        out.extend(self.sweep_presences(&sessions, dry));
        out.extend(self.sweep_windows(&windows));
        self.audit_findings(&out);
        out
    }

    /// Audits what the sweep did itself (`sweep.stale_presence`) and,
    /// when run by hand, what it only reports (`sweep.orphan`,
    /// `sweep.unknown_session`, `sweep.unknown_window`); the watcher's
    /// sweep every 5 minutes would repeat those forever. Retires, resumes
    /// and stops are audited where they happen.
    fn audit_findings(&self, findings: &[Finding]) {
        for f in findings {
            let reported = matches!(f.kind, "orphan" | "unknown_session" | "unknown_window");
            if f.kind == "stale_presence" || (reported && self.actor != super::Actor::Watcher) {
                let project = if f.kind == "orphan" {
                    f.subject.as_str()
                } else {
                    ""
                };
                self.audit(
                    &format!("sweep.{}", f.kind),
                    project,
                    None,
                    "ok",
                    serde_json::json!({ "subject": f.subject, "detail": f.detail }),
                );
            }
        }
    }

    /// One lead record.
    fn sweep_lead(&self, project: &str, state: LeadState, dry: bool, wait: bool) -> Finding {
        let scout = match self.scout.project(project) {
            Ok(Some(s)) => s,
            Ok(None) => {
                return finding(
                    project,
                    "orphan",
                    format!(
                        "crew has a lead record but scout has no such project; left as it is \
                         (`beagle crew stop {project}` stops the lead)"
                    ),
                )
            }
            Err(e) => return finding(project, "error", format!("scout: {e}; nothing done")),
        };
        if scout.is_closed() || state == LeadState::Retiring {
            if dry {
                return finding(
                    project,
                    "would",
                    format!("retire the lead (project is {})", scout.status),
                );
            }
            return match self.retire(project, wait) {
                Ok(Retire::Done(lines)) => finding(project, "retired", lines.join("; ")),
                Ok(Retire::Asked(lines)) => finding(
                    project,
                    "retiring",
                    if lines.is_empty() {
                        "waiting for its write-up".to_owned()
                    } else {
                        lines.join("; ")
                    },
                ),
                Ok(Retire::Busy) => busy(project),
                Err(e) => finding(project, "error", format!("retire: {e}")),
            };
        }
        if matches!(state, LeadState::Stopped | LeadState::Stopping) {
            return finding(
                project,
                "stopped",
                format!("stopped; `beagle crew lead {project}` resumes it"),
            );
        }
        if dry {
            return self.dry_lead(project);
        }
        match self.recover(project) {
            Ok(Recovery::Alive(pid)) => {
                let label = match self.refresh_label(project) {
                    Ok(Some(l)) => format!("; window renamed to \"{l}\""),
                    _ => String::new(),
                };
                finding(project, "alive", format!("pid {pid}{label}"))
            }
            Ok(Recovery::Resumed(lines)) => finding(project, "resumed", lines.join("; ")),
            Ok(Recovery::Stopped(why)) => finding(project, "stopped", why),
            Ok(Recovery::Dead(why)) => finding(project, "dead", why),
            Ok(Recovery::Busy) => busy(project),
            Ok(Recovery::Skipped) => finding(project, "stopped", "nothing to do"),
            Err(e) => finding(project, "error", e),
        }
    }

    fn dry_lead(&self, project: &str) -> Finding {
        match self.state.read_lead(project) {
            Ok(Some(rec)) => match self.alive(&rec) {
                Some(pid) => finding(project, "alive", format!("pid {pid}")),
                None => finding(
                    project,
                    "would",
                    "resume the dead lead, if auto_resume is on and it is under the daily cap",
                ),
            },
            Ok(None) => finding(project, "stopped", "no record"),
            Err(e) => finding(project, "error", e),
        }
    }

    /// The manager (`manager.json`): its ids are known, so the sweep
    /// doesn't call them strangers, and a dead manager is reported. Crew
    /// never resumes or retires the manager by itself.
    fn sweep_manager(
        &self,
        sessions: &mut BTreeSet<String>,
        windows: &mut BTreeSet<String>,
        dry: bool,
    ) -> Option<Finding> {
        let mut rec = match self.state.read_manager() {
            Ok(Some(rec)) => rec,
            Ok(None) => return None,
            Err(e) => {
                let name = names::manager_name(&self.rex_label);
                return Some(finding(&name, "error", e));
            }
        };
        sessions.insert(rec.session_id.clone());
        sessions.extend(rec.previous_sessions.iter().cloned());
        windows.insert(rec.rex.window_id.clone());
        if matches!(rec.state, LeadState::Stopped | LeadState::Stopping) {
            return None;
        }
        if self.alive(&rec).is_some() {
            return None;
        }
        if !dry && self.exited_cleanly(&rec) {
            // Closed with /exit: it left on purpose, like a lead that exits 0.
            let Ok(Some(_lock)) = self.try_lock(super::manager::LOCK) else {
                return None;
            };
            let _ = self.stop_locked(&mut rec, true);
            return Some(finding(
                &rec.name,
                "stopped",
                "the manager exited by itself (exit 0); marked stopped",
            ));
        }
        match self.alive(&rec) {
            Some(_) => None,
            None => Some(finding(
                &rec.name,
                "dead",
                "the manager is not running; crew never resumes it by itself                  (`beagle crew manager` does)",
            )),
        }
    }

    /// Live `lead-*`/`crew-*` sessions crew doesn't know (reported), and
    /// stale presence files of sessions it does (removed).
    fn sweep_presences(&self, known: &BTreeSet<String>, dry: bool) -> Vec<Finding> {
        let mut out = Vec::new();
        for p in self.host.presences() {
            let alive = self.host.pid_alive(p.pid);
            if known.contains(&p.session_id) {
                if !alive {
                    let file = p.file.display().to_string();
                    if dry {
                        out.push(finding(&p.session_id, "would", format!("remove {file}")));
                    } else {
                        self.host.remove_file(&p.file);
                        out.push(finding(
                            &p.session_id,
                            "stale_presence",
                            format!("removed {file} (pid {} gone)", p.pid),
                        ));
                    }
                }
                continue;
            }
            let Some(name) = p.name.as_deref() else {
                continue;
            };
            if alive && (name.starts_with("lead-") || name.starts_with("crew-")) {
                out.push(finding(
                    name,
                    "unknown_session",
                    format!(
                        "live Claude session (pid {}, session {}, folder {}) that crew has no \
                         record of; left alone",
                        p.pid,
                        p.session_id,
                        p.cwd.as_deref().unwrap_or("?")
                    ),
                ));
            }
        }
        out
    }

    /// Windows in crew's Rex session that no record knows (reported).
    fn sweep_windows(&self, known: &BTreeSet<String>) -> Vec<Finding> {
        let session = match self.rex.find_session(&self.rex_label) {
            Ok(Some(s)) => s,
            Ok(None) => return Vec::new(),
            Err(e) => return vec![finding(&self.rex_label, "error", format!("rex: {e}"))],
        };
        match self.rex.list_windows(&session) {
            Ok(list) => list
                .into_iter()
                .filter(|(id, label)| !known.contains(id) && label != names::MANAGER_WINDOW)
                .map(|(id, label)| {
                    finding(
                        &label,
                        "unknown_window",
                        format!(
                            "window {id} in Rex session `{}` with no lead record; left open",
                            self.rex_label
                        ),
                    )
                })
                .collect(),
            Err(e) => vec![finding(&self.rex_label, "error", format!("rex: {e}"))],
        }
    }
}

fn busy(project: &str) -> Finding {
    finding(
        project,
        "busy",
        "another crew command holds its lock; next sweep",
    )
}
