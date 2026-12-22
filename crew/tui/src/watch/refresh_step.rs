//! The watcher's part of the refresh after an upgrade ([`super::refresh`]),
//! once every live check and never under STOP:
//!
//! ```text
//! refresh.json? ──▶ a `beagle crew refresh` running (its pid, its command line)? wait,
//!                   at most RUN_LIMIT; gone without a result ──▶ failed
//!   queued lead no longer running (stopped, retiring, gone) ──▶ skipped
//!   queued lead busy LEAD_LIMIT ──▶ failed (left running as it was)
//!   failures not told ──▶ one `[crew] refresh:` line to the manager
//!   nothing running ──▶ first queued lead idle ≥ SETTLE, input box empty ──▶ spawn
//!                       `beagle crew refresh <p>` (crew's pinned beagle, detached)
//!                   ──▶ every lead done: one `[crew] refresh done:` summary line
//!                   ──▶ then the manager, idle ≥ SETTLE, input box empty ──▶ spawn
//!                       `beagle crew refresh --manager` (no time limit: it waits)
//!   everything done and told ──▶ finished (kept as the upgrade's record)
//! ```

use serde_json::json;

use super::refresh::{self, Item, Queue, Status};
use crate::lead::manager::Told;
use crate::lead::Crew;
use crate::names;
use crate::state::LeadState;

/// How long a session must have sat idle before crew refreshes it, so a
/// lead between two quick turns isn't caught.
pub const SETTLE: i64 = 60;

/// How long a lead may stay busy (queued) before crew gives up on it.
pub const LEAD_LIMIT: i64 = 60 * 60;

/// How long one `beagle crew refresh` may run before crew stops waiting
/// for it (it is never killed).
pub const RUN_LIMIT: i64 = 60 * 60;

/// The `nudge.sent` kind of the lines the manager gets.
pub const KIND: &str = "refresh";

/// One step at `now`: lines for the watcher's log.
pub fn step(crew: &Crew<'_>, now: i64) -> Vec<String> {
    let mut log = Vec::new();
    if crew.state.stop_latched() || !refresh::path(&crew.state).exists() {
        return log;
    }
    let _lock = match refresh::lock(&crew.state) {
        Ok(l) => l,
        Err(e) => return vec![format!("refresh: {e}")],
    };
    let mut q = match refresh::read(&crew.state) {
        Ok(Some(q)) if !q.finished => q,
        Ok(_) => return log,
        Err(e) => return vec![format!("refresh: {e}")],
    };
    let before = q.clone();
    let running = check_running(crew, &mut q, now, &mut log);
    drop_gone(crew, &mut q, now, &mut log);
    let told = tell_failures(crew, &mut q, &mut log);
    if !running && !told {
        start_next(crew, &mut q, now, &mut log);
    }
    let closed = q
        .items
        .iter()
        .all(|i| !i.open() && (i.told || i.status != Status::Failed));
    if closed && (q.summary_told || !q.items.iter().any(Item::is_lead)) {
        q.finished = true;
        log.push(format!("refresh: finished ({})", q.summary()));
    }
    if q != before {
        if let Err(e) = refresh::write(&crew.state, &q) {
            log.push(format!("refresh: {e}"));
        }
    }
    log
}

/// Items whose `beagle crew refresh` ended without writing a result, or
/// ran too long, fail. Whether one still runs.
fn check_running(crew: &Crew<'_>, q: &mut Queue, now: i64, log: &mut Vec<String>) -> bool {
    let mut running = false;
    for item in q.items.iter_mut().filter(|i| i.status == Status::Running) {
        let ours = item.pid.is_some_and(|pid| {
            crew.host.pid_alive(pid)
                && crew
                    .host
                    .command_line(pid)
                    .is_some_and(|c| c.contains("crew refresh"))
        });
        let since = now - item.started_at.unwrap_or(now);
        if ours && since < RUN_LIMIT {
            running = true;
            continue;
        }
        let why = if ours {
            format!(
                "`beagle crew refresh` still running after {} min; left to finish by itself",
                RUN_LIMIT / 60
            )
        } else {
            "`beagle crew refresh` ended without a result (<state>/logs/refresh.log)".to_owned()
        };
        fail(crew, item, why, log);
    }
    running
}

/// Queued items whose session no longer runs are skipped (a dead lead
/// waits for its resume); a lead busy for [`LEAD_LIMIT`] fails.
fn drop_gone(crew: &Crew<'_>, q: &mut Queue, now: i64, log: &mut Vec<String>) {
    for item in q.items.iter_mut().filter(|i| i.status == Status::Queued) {
        let pending = if item.is_lead() {
            matches!(crew.state.read_lead(&item.project), Ok(Some(r))
                if matches!(r.state, LeadState::Alive | LeadState::Starting | LeadState::Dead))
        } else {
            matches!(crew.state.read_manager(), Ok(Some(r)) if crew.alive(&r).is_some())
        };
        if !pending {
            item.status = Status::Skipped;
            item.why = Some("no longer running".to_owned());
            log.push(format!(
                "refresh: {} is no longer running; skipped",
                item.who()
            ));
        } else if item.is_lead() && now - item.queued_at >= LEAD_LIMIT {
            let why = format!("busy for {} min; left running as it was", LEAD_LIMIT / 60);
            fail(crew, item, why, log);
        }
    }
}

fn fail(crew: &Crew<'_>, item: &mut Item, why: String, log: &mut Vec<String>) {
    log.push(format!("refresh: {} not refreshed: {why}", item.who()));
    let action = if item.is_lead() {
        "refresh.lead"
    } else {
        "refresh.manager"
    };
    crew.audit(
        action,
        &item.project,
        None,
        "error",
        json!({ "error": why }),
    );
    (item.status, item.why, item.told) = (Status::Failed, Some(why), false);
    (item.pid, item.started_at) = (None, None);
}

/// One `[crew]` line on every failure the manager hasn't heard of.
/// Whether a line was typed.
fn tell_failures(crew: &Crew<'_>, q: &mut Queue, log: &mut Vec<String>) -> bool {
    let parts: Vec<String> = q
        .items
        .iter()
        .filter(|i| i.status == Status::Failed && !i.told)
        .map(|i| {
            let why = i.why.as_deref().unwrap_or("?");
            if i.is_lead() {
                format!(
                    "{} wasn't refreshed ({why}) and keeps the old rules",
                    i.who()
                )
            } else {
                format!(
                    "crew couldn't restart you onto the new rules ({why}): the user can \
                     `/exit` here and run `beagle crew manager --fresh`"
                )
            }
        })
        .collect();
    if parts.is_empty() {
        return false;
    }
    // Only a manager crew couldn't restart needs the user (`/exit`); a
    // lead left on the old rules runs on as it was.
    let ask = if q
        .items
        .iter()
        .any(|i| !i.is_lead() && i.status == Status::Failed && !i.told)
    {
        "Tell the user in one line: only they can restart you."
    } else {
        "Nothing to do, and nothing to tell the user."
    };
    let line = format!("[crew] refresh: {}. {ask}", parts.join("; "));
    let told = tell(crew, &line, log);
    if told {
        for item in q.items.iter_mut().filter(|i| i.status == Status::Failed) {
            item.told = true;
        }
    }
    told
}

/// Whether the manager got `line` or there is none to get it.
fn tell(crew: &Crew<'_>, line: &str, log: &mut Vec<String>) -> bool {
    match crew.tell_manager(KIND, line, log) {
        Told::Sent => {
            log.push("refresh: told the manager".to_owned());
            true
        }
        Told::Absent => true,
        Told::Busy => false,
    }
}

/// Starts the next refresh: a lead first, the summary once every lead is
/// done, then the manager.
fn start_next(crew: &Crew<'_>, q: &mut Queue, now: i64, log: &mut Vec<String>) {
    if q.items.iter().any(|i| i.is_lead() && i.open()) {
        // A lead a user's answer is being relayed to waits: the handoff
        // nudge would make it busy and could keep the answer out.
        let idle = q.items.iter_mut().find(|i| {
            i.is_lead()
                && i.status == Status::Queued
                && !crate::relay::ledger::pending_for(&crew.state, &i.project)
                && matches!(crew.state.read_lead(&i.project), Ok(Some(r))
                    if crew.session_idle(&r, SETTLE).is_ok())
        });
        if let Some(item) = idle {
            spawn(crew, item, now, log);
        }
        return;
    }
    let manager_next = q
        .items
        .iter()
        .any(|i| !i.is_lead() && i.status == Status::Queued);
    if !q.summary_told && q.items.iter().any(Item::is_lead) {
        let next = if manager_next {
            " Crew restarts you next, once your input box is empty, so you get the new rules \
             too."
        } else {
            ""
        };
        let line = format!(
            "[crew] refresh done (crew {}): {}.{next} Nothing to tell the user.",
            q.version,
            q.summary()
        );
        if tell(crew, &line, log) {
            q.summary_told = true;
            q.items.iter_mut().for_each(|i| i.told = true);
        }
        return;
    }
    let idle = matches!(crew.state.read_manager(), Ok(Some(r))
        if crew.session_idle(&r, SETTLE).is_ok());
    if let Some(item) = q
        .items
        .iter_mut()
        .find(|i| !i.is_lead() && i.status == Status::Queued)
        .filter(|_| idle)
    {
        spawn(crew, item, now, log);
    }
}

/// `beagle crew refresh <p> | --manager`, detached, with crew's own
/// `beagle`, config, state folder and Rex session, as the watcher.
fn spawn(crew: &Crew<'_>, item: &mut Item, now: i64, log: &mut Vec<String>) {
    let target = if item.is_lead() {
        item.project.clone()
    } else {
        "--manager".to_owned()
    };
    let argv = vec![
        crew.beagle(),
        "crew".to_owned(),
        "refresh".to_owned(),
        target.clone(),
    ];
    let mut env = vec![
        (
            crate::config::CONFIG_ENV.to_owned(),
            crate::config::expand(crew.config_path)
                .display()
                .to_string(),
        ),
        (
            crate::state::STATE_ENV.to_owned(),
            crew.state.root().display().to_string(),
        ),
        ("BEAGLE_CREW_ROLE".to_owned(), "watcher".to_owned()),
    ];
    if crew.rex_label != names::REX_SESSION {
        env.push((names::REX_SESSION_ENV.to_owned(), crew.rex_label.clone()));
    }
    let started = crew
        .state
        .dir("logs")
        .map_err(|e| format!("state folder: {e}"))
        .and_then(|d| {
            crew.host
                .spawn_detached(&argv, &env, &d.join("refresh.log"))
        });
    match started {
        Ok(pid) => {
            (item.status, item.pid, item.started_at) = (Status::Running, Some(pid), Some(now));
            let action = if item.is_lead() {
                "refresh.lead"
            } else {
                "refresh.manager"
            };
            let detail = json!({ "step": "started", "pid": pid });
            crew.audit(action, &item.project, None, "ok", detail);
            log.push(format!(
                "refresh: {} is idle; started `beagle crew refresh {target}` (pid {pid})",
                item.who()
            ));
        }
        Err(e) => fail(
            crew,
            item,
            format!("could not start `beagle crew refresh`: {e}"),
            log,
        ),
    }
}
