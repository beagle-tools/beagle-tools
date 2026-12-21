//! The watcher's status lines for the manager (`watch/reports.rs`): a task
//! that closes or goes waiting, a lead idle with work left, and a lead idle
//! with every task closed (asked to finish its project).

use std::collections::BTreeSet;

use super::lead::H;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::watch::reports::{finish_text, Reports, IDLE_AFTER};

fn row(working: &[&str], waiting: &[&str], blocked: &[&str], closed: u64) -> ScoutRow {
    let ids = |v: &[&str]| v.iter().map(|t| (*t).to_owned()).collect();
    ScoutRow {
        id: "alpha".to_owned(),
        status: "active".to_owned(),
        tasks_closed: closed,
        tasks_total: 9,
        working: ids(working),
        waiting: ids(waiting),
        blocked: ids(blocked),
        ..ScoutRow::default()
    }
}

/// A manager and alpha's lead running.
fn setup() -> H {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    h
}

fn check(h: &H, r: &mut Reports, rows: &[ScoutRow]) -> Vec<String> {
    let leads: BTreeSet<String> = ["alpha".to_owned()].into();
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| r.check(c, rows, &leads, now))
}

fn status_lines(h: &H) -> Vec<String> {
    h.world
        .borrow()
        .typed
        .iter()
        .filter(|(_, t)| t.starts_with("[crew] status:"))
        .map(|(_, t)| t.clone())
        .collect()
}

#[test]
fn a_closed_task_and_a_new_wait_are_told_once_after_the_first_look() {
    let h = setup();
    let mut r = Reports::default();
    assert_eq!(
        check(&h, &mut r, &[row(&["03-a"], &[], &[], 2)]),
        Vec::<String>::new()
    );
    assert_eq!(
        status_lines(&h),
        Vec::<String>::new(),
        "the first look only learns"
    );
    check(&h, &mut r, &[row(&[], &["04-b"], &[], 3)]);
    assert_eq!(
        status_lines(&h),
        [
            "[crew] status: alpha 03-a done (3/9); alpha 04-b waiting. Tell the user in one \
          line; nudge an idle lead or check its PR."
        ]
    );
    check(&h, &mut r, &[row(&[], &["04-b"], &[], 3)]);
    assert_eq!(status_lines(&h).len(), 1, "nothing new, nothing told");
}

#[test]
fn an_idle_lead_with_work_left_is_told_once_per_idle_stretch() {
    let h = setup();
    let mut r = Reports::default();
    let pid = h.state().read_lead("alpha").unwrap().unwrap().pid.unwrap();
    let now = h.world.borrow().clock;
    let idle = |since: i64| {
        let mut w = h.world.borrow_mut();
        let p = w.presences.iter_mut().find(|p| p.pid == pid).unwrap();
        p.idle_since = Some(since);
    };
    idle(now - IDLE_AFTER + 60);
    check(&h, &mut r, &[row(&[], &["04-b"], &[], 3)]);
    assert_eq!(
        status_lines(&h),
        Vec::<String>::new(),
        "not idle long enough"
    );
    idle(now - IDLE_AFTER - 60);
    check(&h, &mut r, &[row(&[], &["04-b"], &[], 3)]);
    let lines = status_lines(&h);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("alpha's lead has been idle 16 min with 6 open tasks, on 04-b"),
        "{lines:?}"
    );
    check(&h, &mut r, &[row(&[], &["04-b"], &[], 3)]);
    assert_eq!(status_lines(&h).len(), 1, "told once");
    // A lead waiting on the user is not idle: `needs you` covers it.
    let h = setup();
    let mut r = Reports::default();
    let pid = h.state().read_lead("alpha").unwrap().unwrap().pid.unwrap();
    let now = h.world.borrow().clock;
    h.world
        .borrow_mut()
        .presences
        .iter_mut()
        .find(|p| p.pid == pid)
        .unwrap()
        .idle_since = Some(now - 2 * IDLE_AFTER);
    check(&h, &mut r, &[row(&[], &[], &["05-c"], 3)]);
    assert_eq!(status_lines(&h), Vec::<String>::new());
}

/// Marks alpha's lead idle since `since`.
fn idle_since(h: &H, since: i64) {
    let pid = h.record("alpha").pid.unwrap();
    let mut w = h.world.borrow_mut();
    let p = w.presences.iter_mut().find(|p| p.pid == pid).unwrap();
    p.idle_since = Some(since);
}

/// How often the finish line was typed into alpha's lead's pane.
fn finish_asks(h: &H) -> usize {
    let block = h.record("alpha").rex.block_id;
    let text = finish_text("alpha");
    let w = h.world.borrow();
    w.typed
        .iter()
        .filter(|(b, t)| *b == block && *t == text)
        .count()
}

#[test]
fn an_idle_lead_with_every_task_closed_is_asked_to_finish_once_per_idle_stretch() {
    let h = setup();
    let mut r = Reports::default();
    let now = h.world.borrow().clock;
    let finished = row(&[], &[], &[], 9);
    idle_since(&h, now - IDLE_AFTER - 60);
    // A half-written input in the lead's pane is never typed over.
    let block = h.record("alpha").rex.block_id;
    h.world
        .borrow_mut()
        .screens
        .insert(block.clone(), "❯ half a thought".to_owned());
    check(&h, &mut r, std::slice::from_ref(&finished));
    assert_eq!(finish_asks(&h), 0);
    assert_eq!(status_lines(&h), Vec::<String>::new());
    h.world.borrow_mut().screens.remove(&block);
    let log = check(&h, &mut r, std::slice::from_ref(&finished));
    assert_eq!(finish_asks(&h), 1, "{log:?}");
    assert_eq!(
        status_lines(&h),
        [
            "[crew] status: alpha's lead is idle with every task closed; asked it to finish \
          the project. Tell the user in one line; nudge an idle lead or check its PR."
        ]
    );
    assert!(
        finish_text("alpha").contains("finish the project (see \"Finishing the project\")"),
        "the lead prompt's section name"
    );
    check(&h, &mut r, std::slice::from_ref(&finished));
    assert_eq!(finish_asks(&h), 1, "once per idle stretch");
    assert_eq!(status_lines(&h).len(), 1);
    // A new idle stretch asks again.
    idle_since(&h, now - IDLE_AFTER - 30);
    check(&h, &mut r, &[finished]);
    assert_eq!(finish_asks(&h), 2);
    assert_eq!(status_lines(&h).len(), 2);
}

#[test]
fn a_closed_or_empty_project_is_never_asked_to_finish() {
    let h = setup();
    let mut r = Reports::default();
    let now = h.world.borrow().clock;
    idle_since(&h, now - 2 * IDLE_AFTER);
    let mut done = row(&[], &[], &[], 9);
    done.status = "done".to_owned();
    let mut empty = row(&[], &[], &[], 0);
    empty.tasks_total = 0;
    for rows in [[done], [empty]] {
        check(&h, &mut r, &rows);
    }
    assert_eq!(finish_asks(&h), 0);
    assert_eq!(status_lines(&h), Vec::<String>::new());
}
