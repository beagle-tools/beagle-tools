//! The watcher's look at leads' panes (`relay/dialogs.rs`): a permission
//! prompt seen twice gets a code and one line to the manager, and its
//! code dies when it closes.

use std::collections::BTreeSet;

use super::dialog::{IDLE, PROMPT, TRUST};
use super::lead::H;
use crate::lead::Actor;
use crate::relay::code_for;
use crate::relay::dialog::find;
use crate::relay::dialogs::{self, Dialogs};
use crate::relay::hook::Input;
use crate::relay::ledger::Entry;

/// A running manager and two leads, alpha and beta, panes at rest.
pub(super) fn setup() -> H {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    let beta = h.fx.path("beta");
    h.run(Actor::User, |c| c.start("beta", Some(&beta)))
        .unwrap();
    h.world.borrow_mut().typed.clear(); // the leads' briefs
    h
}

/// `project`'s lead's block id.
pub(super) fn block(h: &H, project: &str) -> String {
    h.state().read_lead(project).unwrap().unwrap().rex.block_id
}

/// `screen` in `project`'s lead's pane.
pub(super) fn show(h: &H, project: &str, screen: &str) {
    let b = block(h, project);
    h.world.borrow_mut().screens.insert(b, screen.to_owned());
}

/// One live check.
pub(super) fn check(h: &H, d: &mut Dialogs) -> Vec<String> {
    let now = h.world.borrow().clock;
    let leads: BTreeSet<String> = h.state().lead_projects().into_iter().collect();
    h.run(Actor::Watcher, |c| d.check(c, &leads, now))
}

/// Everything typed or pressed in `project`'s lead's pane.
pub(super) fn typed_in(h: &H, project: &str) -> Vec<String> {
    let b = block(h, project);
    h.world
        .borrow()
        .typed
        .iter()
        .filter(|(at, _)| *at == b)
        .map(|(_, t)| t.clone())
        .collect()
}

/// Lines typed into the manager's pane that start with `head`.
pub(super) fn told(h: &H, head: &str) -> Vec<String> {
    let b = h.state().read_manager().unwrap().unwrap().rex.block_id;
    h.world
        .borrow()
        .typed
        .iter()
        .filter(|(at, t)| *at == b && t.starts_with(head))
        .map(|(_, t)| t.clone())
        .collect()
}

/// The user types `prompt` in the manager chat; Claude Code saves it.
pub(super) fn type_in_manager(h: &H, id: &str, prompt: &str) -> Entry {
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    let input = Input {
        session_id: session.clone(),
        prompt_id: id.to_owned(),
        prompt: prompt.to_owned(),
    };
    let entry = h
        .run(Actor::Manager, |c| c.note_prompt(&input))
        .unwrap()
        .unwrap()
        .entries
        .remove(0);
    h.world
        .borrow_mut()
        .user_turns
        .push((session, id.to_owned(), prompt.to_owned()));
    entry
}

#[test]
fn a_prompt_seen_twice_is_told_once_and_dropped_when_gone() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", PROMPT);
    check(&h, &mut d);
    assert_eq!(dialogs::read(&h.state()), vec![], "seen once: nothing yet");
    assert_eq!(told(&h, "[crew] needs you"), Vec::<String>::new());

    check(&h, &mut d);
    let open = dialogs::read(&h.state());
    assert_eq!(open.len(), 1);
    let fp = find(PROMPT).unwrap().fingerprint;
    let code = code_for("alpha", "dialog", &fp);
    assert_eq!(
        (open[0].code.as_str(), open[0].project.as_str()),
        (code.as_str(), "alpha")
    );
    assert!(open[0].told);
    assert_eq!(
        told(&h, "[crew] needs you"),
        [format!(
            "[crew] needs you [{code}]: alpha's lead asks permission: Bash command · git push \
             origin main · Push the branch to origin. Answer here with \"{code} yes\" or \
             \"{code} no\"; crew presses it only on that same prompt."
        )]
    );

    check(&h, &mut d);
    assert_eq!(told(&h, "[crew] needs you").len(), 1, "told once");

    show(&h, "alpha", IDLE);
    check(&h, &mut d);
    assert_eq!(dialogs::read(&h.state()), vec![], "gone: its code dies");
    // Nothing was ever pressed in a lead's pane.
    assert_eq!(typed_in(&h, "alpha"), Vec::<String>::new());
    assert_eq!(typed_in(&h, "beta"), Vec::<String>::new());
}

#[test]
fn a_busy_manager_is_told_once_its_input_box_is_empty() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", PROMPT);
    h.world.borrow_mut().input = Some("half a sentence".to_owned());
    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(told(&h, "[crew] needs you"), Vec::<String>::new());
    assert!(!dialogs::read(&h.state())[0].told);
    h.world.borrow_mut().input = None;
    check(&h, &mut d);
    check(&h, &mut d);
    assert_eq!(told(&h, "[crew] needs you").len(), 1);
}

#[test]
fn the_trust_dialog_and_an_empty_input_box_never_get_a_code() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", TRUST);
    show(&h, "beta", IDLE);
    for _ in 0..3 {
        check(&h, &mut d);
    }
    assert_eq!(dialogs::read(&h.state()), vec![]);
    assert_eq!(told(&h, "[crew] needs you"), Vec::<String>::new());
}

#[test]
fn another_prompt_in_the_same_pane_starts_over() {
    let h = setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", PROMPT);
    check(&h, &mut d);
    check(&h, &mut d);
    show(&h, "alpha", &super::dialog::other_command());
    check(&h, &mut d);
    assert_eq!(dialogs::read(&h.state()), vec![], "the first closed");
    check(&h, &mut d);
    let open = dialogs::read(&h.state());
    assert_eq!(open.len(), 1);
    assert!(open[0].summary.contains("--force"));
    assert_eq!(told(&h, "[crew] needs you").len(), 2);
}
