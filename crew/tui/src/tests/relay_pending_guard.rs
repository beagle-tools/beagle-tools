//! Crew types nothing of its own into a lead while a user's answer to it
//! waits to be relayed: no finish nudge, no idle report, no refresh. A
//! lead made busy first could leave the answer to be refused.

use std::collections::BTreeSet;

use super::lead::H;
use crate::lead::{Actor, Refreshed};
use crate::ports::ScoutRow;
use crate::relay::ledger::{self, Entry, Outcome};
use crate::watch::reports::{finish_text, Reports, IDLE_AFTER};

/// A pending answer (or, with `outcome`, its closing line) for alpha.
fn ledger_line(h: &H, outcome: Outcome) {
    let entry = Entry {
        at: "2026-12-16T22:41:17Z".to_owned(),
        unix: h.world.borrow().clock,
        session_id: "manager-session".to_owned(),
        prompt_id: "p1".to_owned(),
        sha256: "00".to_owned(),
        chars: 8,
        outcome,
        code: Some("k3f7".to_owned()),
        dialog: false,
        project: Some("alpha".to_owned()),
        task: Some("03-add-retry".to_owned()),
        blocked_at: Some("2026-12-16T22:00:00Z".to_owned()),
        answer: Some("yes".to_owned()),
        message: None,
        reason: None,
    };
    ledger::append(&h.state(), &entry).unwrap();
}

fn idle(h: &H, secs: i64) {
    let pid = h.record("alpha").pid.unwrap();
    let mut w = h.world.borrow_mut();
    let since = w.clock - secs;
    let p = w.presences.iter_mut().find(|p| p.pid == pid).unwrap();
    p.idle_since = Some(since);
}

fn check(h: &H, r: &mut Reports, row: &ScoutRow) {
    let leads: BTreeSet<String> = ["alpha".to_owned()].into();
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| {
        r.check(c, std::slice::from_ref(row), &leads, now)
    });
}

fn finished_row() -> ScoutRow {
    ScoutRow {
        id: "alpha".to_owned(),
        status: "active".to_owned(),
        tasks_closed: 9,
        tasks_total: 9,
        ..ScoutRow::default()
    }
}

fn setup() -> H {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.start("alpha").unwrap();
    h
}

#[test]
fn the_pending_ledger_line_is_seen_until_it_closes() {
    let h = setup();
    assert!(!ledger::pending_for(&h.state(), "alpha"));
    ledger_line(&h, Outcome::Pending);
    assert!(ledger::pending_for(&h.state(), "alpha"));
    assert!(!ledger::pending_for(&h.state(), "beta"));
    ledger_line(&h, Outcome::Sent);
    assert!(!ledger::pending_for(&h.state(), "alpha"));
}

#[test]
fn no_finish_nudge_or_idle_report_while_an_answer_waits() {
    let h = setup();
    let mut r = Reports::default();
    idle(&h, IDLE_AFTER + 60);
    ledger_line(&h, Outcome::Pending);
    check(&h, &mut r, &finished_row());
    let typed = h.typed();
    assert!(!typed.contains(&finish_text("alpha")), "{typed:?}");
    assert!(
        !typed.iter().any(|t| t.starts_with("[crew] status:")),
        "{typed:?}"
    );
    // Relayed: the same idle stretch is now asked about.
    ledger_line(&h, Outcome::Sent);
    check(&h, &mut r, &finished_row());
    assert!(h.typed().contains(&finish_text("alpha")));
}

#[test]
fn a_refresh_waits_while_an_answer_waits() {
    let h = setup();
    idle(&h, 120);
    ledger_line(&h, Outcome::Pending);
    let busy = h.run(Actor::User, |c| c.refresh_lead("alpha"));
    assert_eq!(
        busy,
        Refreshed::Busy("a user's answer is being relayed to it".to_owned())
    );
    assert!(!h.typed().iter().any(|t| t.starts_with("[crew] Stopping")));
}
