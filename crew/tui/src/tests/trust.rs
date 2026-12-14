//! Claude Code's folder-trust prompt: crew shows it in the window and
//! waits for the user's click, never answering it itself; callers with
//! nobody at hand (the watcher) report instead.

use super::lead::H;
use crate::fakes::UserAct;
use crate::lead::{Actor, Recovery};
use crate::state::LeadState;

fn untrusted(h: &H, act: Option<(u32, UserAct)>) {
    let mut w = h.world.borrow_mut();
    w.untrusted = true;
    w.user_acts = act;
}

/// Nothing but crew's own brief (after Claude came up) was typed.
fn nothing_typed_but_the_brief(h: &H) {
    let typed = h.typed();
    assert!(
        typed
            .iter()
            .all(|t| t.starts_with("[crew]") || t == "\r" || t == "<enter>")
            && typed.first().is_none_or(|t| t.starts_with("[crew]")),
        "{typed:?}"
    );
}

#[test]
fn an_untrusted_folder_shows_claudes_prompt_and_carries_on_after_the_click() {
    let h = H::new("");
    untrusted(&h, Some((3, UserAct::Trust)));
    let report = h.start("alpha").unwrap();
    assert!(report[0].contains("lead started"), "{report:?}");
    assert_eq!(h.record("alpha").state, LeadState::Alive);
    assert_eq!(h.windows(), 1);
    let w = h.world.borrow();
    assert_eq!(w.notices.len(), 1, "one line: {:?}", w.notices);
    assert!(
        w.notices[0].contains("Yes, I trust this folder")
            && w.notices[0].contains("alpha · 03 add-retry"),
        "{:?}",
        w.notices
    );
    assert_eq!(w.focused.len(), 1, "the window is focused for the click");
    assert!(!w.catching, "Ctrl-C acts as usual again");
    drop(w);
    nothing_typed_but_the_brief(&h);
    assert!(h.typed().iter().any(|t| t.contains("You are the lead")));
}

#[test]
fn no_exit_at_the_prompt_closes_cleanly_and_says_so() {
    let h = H::new("");
    untrusted(&h, Some((2, UserAct::Decline)));
    let err = h.start("alpha").unwrap_err();
    assert!(
        err.contains("\"No, exit\"") && err.contains("`beagle crew start alpha` asks again"),
        "{err}"
    );
    assert!(!err.contains('\n'), "one line: {err}");
    assert_eq!(h.windows(), 0);
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    assert_eq!(h.typed(), Vec::<String>::new());
}

#[test]
fn ctrl_c_cancels_the_wait_and_closes_the_window() {
    let h = H::new("");
    untrusted(&h, Some((1, UserAct::Interrupt)));
    let err = h.start("alpha").unwrap_err();
    assert!(
        err.starts_with("cancelled; crew closed the window"),
        "{err}"
    );
    assert_eq!(h.windows(), 0);
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    assert!(!h.world.borrow().catching);
    assert_eq!(h.typed(), Vec::<String>::new());
}

#[test]
fn nobody_answering_times_out_and_never_types_into_the_prompt() {
    let h = H::new("");
    untrusted(&h, None);
    let err = h.start("alpha").unwrap_err();
    assert!(
        err.contains("nobody answered") && err.contains("within 10s"),
        "{err}"
    );
    assert_eq!(h.windows(), 0);
    assert_eq!(h.typed(), Vec::<String>::new());
    // Stopped, not dead: the watcher must not retry a folder only the
    // user can trust (the dry run saw it retry every 10 s).
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    let r = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    assert!(matches!(r, Recovery::Skipped), "{r:?}");
    assert_eq!(h.windows(), 0);
    // Once trusted, the same command starts it.
    h.world.borrow_mut().untrusted = false;
    let report = h.start("alpha").unwrap();
    assert!(report.iter().any(|l| l.contains("lead")), "{report:?}");
    assert_eq!(h.record("alpha").state, LeadState::Alive);
}

#[test]
fn a_prompt_despite_a_trust_record_is_waited_on_too() {
    // Claude Code shows the prompt although ~/.claude.json says trusted
    // (a record above the git root): the screen decides.
    let h = H::new("");
    h.world.borrow_mut().trust_dialog = true;
    let err = h.start("alpha").unwrap_err();
    assert!(err.contains("nobody answered"), "{err}");
    assert_eq!(h.typed(), Vec::<String>::new());
    h.world.borrow_mut().user_acts = Some((2, UserAct::Trust));
    h.start("alpha").unwrap();
    assert_eq!(h.record("alpha").state, LeadState::Alive);
}

#[test]
fn the_manager_waits_for_the_click_as_well() {
    let h = H::new("");
    untrusted(&h, Some((0, UserAct::Decline)));
    let err = h.run(Actor::User, |c| c.manager(false)).unwrap_err();
    assert!(err.contains("`beagle crew manager` asks again"), "{err}");
    assert!(!err.contains("start the lead"), "{err}");
    h.world.borrow_mut().user_acts = Some((1, UserAct::Trust));
    let report = h.run(Actor::User, |c| c.manager(false)).unwrap();
    assert!(
        report.iter().any(|l| l.starts_with("manager ")),
        "{report:?}"
    );
    let rec = h.state().read_manager().unwrap().unwrap();
    assert_eq!(rec.state, LeadState::Alive);
}

#[test]
fn the_watcher_never_waits_it_reports_and_leaves_the_lead_stopped() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    let before = h.windows();
    untrusted(&h, Some((0, UserAct::Trust)));
    let r = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    let Recovery::Stopped(why) = r else {
        panic!("{r:?}")
    };
    assert!(
        why.contains("only you can trust it: run `beagle crew start alpha`"),
        "{why}"
    );
    assert_eq!(h.windows(), before, "no window opened");
    assert_eq!(h.world.borrow().notices, Vec::<String>::new());
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    let again = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    assert!(matches!(again, Recovery::Skipped), "{again:?}");
}
