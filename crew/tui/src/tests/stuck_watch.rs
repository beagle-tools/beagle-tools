//! The watcher's look for leads stuck on a login, limit or overload
//! screen (`relay/stuck_watch.rs`): seen twice, the manager hears once;
//! crew never presses or types in the lead's pane.

use super::dialog::IDLE;
use super::dialog_watch::{check, setup, show, told, typed_in};
use super::stuck::{stuck_on, LIMIT, LOGIN, OVERLOADED};
use crate::relay::dialogs::Dialogs;
use crate::watch::needs_you::HOLD_FOR;

const HEAD: &str = "[crew] needs you: ";

/// No key was ever pressed, and nothing typed, in either lead's pane.
fn hands_off(h: &super::lead::H) {
    for project in ["alpha", "beta"] {
        let typed = typed_in(h, project);
        assert!(
            !typed.iter().any(|t| t.starts_with('<')),
            "{project}: {typed:?}"
        );
        assert_eq!(typed, Vec::<String>::new(), "{project}");
    }
}

#[test]
fn a_stuck_screen_seen_twice_is_told_once() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", &stuck_on(LOGIN));
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD), Vec::<String>::new(), "seen once: nothing");

    check(&h, &mut d);
    assert_eq!(
        told(&h, HEAD),
        [
            "[crew] needs you: alpha's lead is stuck: Not logged in · Please run /login. Run \
          `claude /login` (or fix the API key) in any terminal, then `beagle crew lead alpha` \
          resumes it."
        ]
    );

    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 1, "still there: not again");
    hands_off(&h);
}

#[test]
fn each_kind_says_what_to_do() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", &stuck_on(LIMIT));
    show(&h, "beta", &stuck_on(OVERLOADED));
    check(&h, &mut d);
    check(&h, &mut d);
    let lines = told(&h, HEAD);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.contains(
        &"[crew] needs you: alpha's lead is stuck: You've hit your session limit · resets 3pm \
          (Europe/Berlin). It waits for the limit to reset; nothing to do unless it stays stuck \
          after the reset time."
            .to_owned()
    ));
    assert!(lines.contains(
        &"[crew] needs you: beta's lead is stuck: API Error: Repeated 529 Overloaded errors. \
          Usually clears by itself; if it stays, `beagle crew lead beta --fresh` after its \
          handoff."
            .to_owned()
    ));
    hands_off(&h);
}

#[test]
fn a_changed_or_gone_screen_is_forgotten() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", &stuck_on(LOGIN));
    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 1);

    // Another line: a new stretch, seen twice before it is told.
    show(&h, "alpha", &stuck_on(LIMIT));
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 1);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 2);

    // Gone, then back: told again.
    show(&h, "alpha", IDLE);
    check(&h, &mut d);
    show(&h, "alpha", &stuck_on(LIMIT));
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 2);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 3);
    hands_off(&h);
}

#[test]
fn a_screen_seen_once_between_others_is_never_told() {
    let h = setup();
    let mut d = Dialogs::default();
    for screen in [
        stuck_on(LOGIN),
        IDLE.to_owned(),
        stuck_on(LOGIN),
        stuck_on(LIMIT),
    ] {
        show(&h, "alpha", &screen);
        check(&h, &mut d);
    }
    assert_eq!(told(&h, HEAD), Vec::<String>::new());
}

#[test]
fn a_busy_manager_is_told_once_its_input_box_is_empty() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", &stuck_on(LOGIN));
    h.world.borrow_mut().input = Some("half a sentence".to_owned());
    check(&h, &mut d);
    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD), Vec::<String>::new(), "held");
    h.world.borrow_mut().input = None;
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 1);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD).len(), 1);
    hands_off(&h);
}

#[test]
fn a_manager_busy_past_the_hold_is_not_told_that_stretch() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", &stuck_on(LOGIN));
    h.world.borrow_mut().input = Some("a long draft".to_owned());
    check(&h, &mut d);
    check(&h, &mut d);
    h.world.borrow_mut().clock += HOLD_FOR;
    let log = check(&h, &mut d);
    assert!(log.iter().any(|l| l.contains("stayed busy")), "{log:?}");
    h.world.borrow_mut().input = None;
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD), Vec::<String>::new());
}

#[test]
fn a_dead_lead_is_not_looked_at() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", &stuck_on(LOGIN));
    let b = super::dialog_watch::block(&h, "alpha");
    let pid = h.world.borrow().blocks[&b];
    h.world.borrow_mut().exit(pid);
    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(told(&h, HEAD), Vec::<String>::new());
}
