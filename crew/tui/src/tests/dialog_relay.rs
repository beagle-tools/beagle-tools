//! Answering a lead's permission prompt from the manager chat
//! (`relay/press.rs`): `<code> yes` presses Enter on "1. Yes" and `<code>
//! no` presses Escape, only on that same prompt, only in that lead's pane.

use super::dialog::{on_option_two, other_command, PROMPT};
use super::dialog_watch::{check, setup, show, told, type_in_manager, typed_in};
use super::lead::H;
use crate::lead::Actor;
use crate::relay::context::context;
use crate::relay::dialogs::{self, Dialogs};
use crate::relay::hook::Noted;
use crate::relay::ledger::{self, Entry, Outcome};

/// [`setup`] with alpha's prompt open; its code.
fn open() -> (H, Dialogs, String) {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", PROMPT);
    check(&h, &mut d);
    check(&h, &mut d);
    let code = dialogs::read(&h.state())[0].code.clone();
    (h, d, code)
}

fn one(e: &Entry) -> Noted {
    Noted {
        entries: vec![e.clone()],
        problem: None,
    }
}

fn relay(h: &H) -> (Vec<String>, bool) {
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| c.relay_pending(now))
}

fn last(h: &H) -> Entry {
    ledger::read(&h.state()).pop().unwrap()
}

fn audit(h: &H) -> String {
    std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap()
}

#[test]
fn yes_presses_enter_once_on_that_prompt_and_the_manager_is_told() {
    let (h, _, code) = open();
    let e = type_in_manager(&h, "p1", &format!("{code} Yes, go ahead"));
    assert!(e.dialog);
    assert_eq!(
        (e.outcome, e.answer.as_deref()),
        (Outcome::Pending, Some("yes"))
    );
    assert!(context(&one(&e), true)
        .unwrap()
        .contains("that same prompt"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), ["<enter>"]);
    assert_eq!(typed_in(&h, "beta"), Vec::<String>::new());
    let sent = last(&h);
    assert_eq!(
        (sent.outcome, sent.answer.as_deref()),
        (Outcome::Sent, Some("yes"))
    );
    assert_eq!(
        told(&h, "[crew] answered"),
        [format!(
            "[crew] answered {code}: pressed Yes (allowed once) on alpha's lead's permission \
             prompt."
        )]
    );
    let log = audit(&h);
    assert!(
        log.contains("\"relay.sent\"") && log.contains("\"kind\":\"dialog\""),
        "{log}"
    );
    assert!(!log.contains("go ahead"), "no words in the audit");
    // Nothing more on the next round.
    assert_eq!(relay(&h), (vec![], false));
    assert_eq!(typed_in(&h, "alpha").len(), 1);
}

#[test]
fn no_presses_escape() {
    let (h, _, code) = open();
    type_in_manager(&h, "p1", &format!("{code} n"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), ["<escape>"]);
    assert_eq!(last(&h).outcome, Outcome::Sent);
    assert_eq!(told(&h, "[crew] answered").len(), 1);
}

#[test]
fn anything_but_yes_or_no_is_refused_and_nothing_is_pressed() {
    let (h, _, code) = open();
    let e = type_in_manager(&h, "p1", &format!("{code} maybe later"));
    assert_eq!(
        (e.outcome, e.reason.as_deref()),
        (Outcome::Refused, Some("answer yes or no"))
    );
    assert!(context(&one(&e), true).unwrap().contains("only yes or no"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), Vec::<String>::new());
}

/// `<code> yes` refused for `reason` with nothing pressed anywhere.
fn refused(h: &H, code: &str, reason: &str) {
    type_in_manager(h, "p1", &format!("{code} yes"));
    relay(h);
    assert_eq!(typed_in(h, "alpha"), Vec::<String>::new());
    assert_eq!(typed_in(h, "beta"), Vec::<String>::new());
    let e = last(h);
    assert_eq!(
        (e.outcome, e.reason.as_deref()),
        (Outcome::Refused, Some(reason))
    );
    assert_eq!(told(h, "[crew] not answered").len(), 1);
    assert!(audit(h).contains("\"relay.refused\""));
}

#[test]
fn a_changed_prompt_is_refused() {
    let (h, _, code) = open();
    show(&h, "alpha", &other_command());
    refused(&h, &code, "the prompt changed or closed");
}

#[test]
fn a_closed_prompt_is_refused() {
    let (h, mut d, code) = open();
    show(&h, "alpha", super::dialog::IDLE);
    check(&h, &mut d);
    // Its code died with it: the hook no longer knows it.
    let e = type_in_manager(&h, "p1", &format!("{code} yes"));
    assert_eq!(e.outcome, Outcome::UnknownCode);
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), Vec::<String>::new());
}

#[test]
fn yes_with_the_cursor_on_option_two_is_refused() {
    let (h, _, code) = open();
    show(&h, "alpha", &on_option_two());
    refused(
        &h,
        &code,
        "the cursor is not on \"1. Yes\" (answer in the lead's window)",
    );
}

#[test]
fn a_prompt_that_does_not_close_is_refused_after_one_key() {
    let (h, _, code) = open();
    h.world.borrow_mut().screen_sticks = true;
    type_in_manager(&h, "p1", &format!("{code} yes"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), ["<enter>"]);
    let e = last(&h);
    assert_eq!(
        (e.outcome, e.reason.as_deref()),
        (Outcome::Refused, Some("the prompt didn't close"))
    );
}

#[test]
fn a_used_code_is_refused_and_a_prompt_back_again_is_a_new_one() {
    let (h, mut d, code) = open();
    type_in_manager(&h, "p1", &format!("{code} yes"));
    relay(&h);
    // The same prompt is back before the watcher looked again.
    show(&h, "alpha", PROMPT);
    type_in_manager(&h, "p2", &format!("{code} yes"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), ["<enter>"]);
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("its code was already used")
    );
    // Once the watcher saw it close and come back, it is a new prompt.
    show(&h, "alpha", super::dialog::IDLE);
    check(&h, &mut d);
    h.world.borrow_mut().clock += 10;
    show(&h, "alpha", PROMPT);
    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(
        dialogs::read(&h.state())[0].code,
        code,
        "same prompt, same code"
    );
    type_in_manager(&h, "p3", &format!("{code} no"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), ["<enter>", "<escape>"]);
}

#[test]
fn only_the_lead_the_code_names_is_touched() {
    let (h, mut d, code) = open();
    show(&h, "beta", PROMPT);
    check(&h, &mut d);
    check(&h, &mut d);
    let open = dialogs::read(&h.state());
    assert_eq!(open.len(), 2);
    assert_ne!(
        open[0].code, open[1].code,
        "each lead's prompt has its own code"
    );
    type_in_manager(&h, "p1", &format!("{code} yes"));
    relay(&h);
    assert_eq!(typed_in(&h, "alpha"), ["<enter>"]);
    assert_eq!(typed_in(&h, "beta"), Vec::<String>::new());
    let b = super::dialog_watch::block(&h, "beta");
    assert!(
        h.world.borrow().screens.contains_key(&b),
        "beta's prompt is still up"
    );
}

#[test]
fn a_dead_lead_is_refused() {
    let (h, _, code) = open();
    let pid = h.state().read_lead("alpha").unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    refused(&h, &code, "alpha's lead is not running");
}
