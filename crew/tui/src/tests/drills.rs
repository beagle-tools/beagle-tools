//! Findings of the failure drills (`crew/docs/research/drills.md`): real
//! Rex closes a pane when its program ends, so the exit code is lost, and
//! Claude removes its presence file on `/exit` and on SIGTERM alike. A
//! lead that was told `/exit` stays down; one killed or shut down by the
//! machine comes back under the cap.

use super::lead::H;
use crate::lead::{Actor, Recovery};
use crate::state::LeadState;

/// A started lead `alpha` whose exit code Rex will lose, and its pid.
fn started() -> (H, u32) {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.world.borrow_mut().rex_loses_exit = true;
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().clock += 30;
    (h, pid)
}

fn recover(h: &H) -> Recovery {
    h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap()
}

#[test]
fn a_typed_exit_is_a_clean_stop_without_the_exit_code() {
    let (h, pid) = started();
    h.world.borrow_mut().type_exit(pid);
    let r = recover(&h);
    let Recovery::Stopped(line) = r else {
        panic!("{r:?}")
    };
    assert!(line.contains("/exit typed"), "{line}");
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    assert_eq!(h.windows(), 0, "never resumed");
    assert!(matches!(recover(&h), Recovery::Skipped));
}

#[test]
fn sigterm_and_kill_9_are_crashes_and_are_resumed() {
    // SIGTERM (a Mac restart): presence file gone, nothing typed.
    let (h, pid) = started();
    h.world.borrow_mut().term(pid);
    assert!(matches!(recover(&h), Recovery::Resumed(_)));
    assert_eq!(h.record("alpha").restarts.len(), 1);
    // kill -9: presence file left behind.
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    assert!(matches!(recover(&h), Recovery::Resumed(_)));
    assert_eq!(h.windows(), 1, "one lead");
}

#[test]
fn an_exit_typed_before_the_last_resume_does_not_count() {
    let (h, pid) = started();
    h.world.borrow_mut().type_exit(pid);
    assert!(matches!(recover(&h), Recovery::Stopped(_)));
    h.world.borrow_mut().clock += 60;
    h.lead("alpha", false).unwrap();
    h.world.borrow_mut().clock += 60;
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().term(pid);
    assert!(matches!(recover(&h), Recovery::Resumed(_)));
}

#[test]
fn a_typed_exit_in_another_session_does_not_count() {
    let (h, pid) = started();
    let other = ("someone-else".to_owned(), "/exit".to_owned(), 1_797_000_100);
    h.world.borrow_mut().history.push(other);
    h.world.borrow_mut().term(pid);
    assert!(matches!(recover(&h), Recovery::Resumed(_)));
}

#[test]
fn history_lines_parse() {
    let text = concat!(
        r#"{"display":"/exit","timestamp":1797011071535,"sessionId":"a"}"#,
        "\n",
        r#"{"display":"hello","timestamp":1797011000000,"sessionId":"b"}"#,
        "\n",
        "not json\n",
    );
    let last = crate::system::last_prompt_in(text, "a");
    assert_eq!(last, Some(("/exit".to_owned(), 1_797_011_071)));
    assert_eq!(crate::system::last_prompt_in(text, "b").unwrap().0, "hello");
    assert_eq!(crate::system::last_prompt_in(text, "c"), None);
}

#[test]
fn a_manager_closed_before_its_first_message_starts_fresh() {
    let h = H::new("");
    let run = |fresh| h.run(Actor::User, |c| c.manager(fresh));
    run(false).unwrap();
    let old = h.state().read_manager().unwrap().unwrap();
    h.world
        .borrow_mut()
        .no_transcript
        .push(old.session_id.clone());
    h.world.borrow_mut().term(old.pid.unwrap());
    let report = run(false).unwrap();
    assert!(report[0].contains("no transcript"), "{report:?}");
    let new = h.state().read_manager().unwrap().unwrap();
    assert_ne!(new.session_id, old.session_id);
    assert_eq!(new.previous_sessions, vec![old.session_id]);
    assert_eq!(new.state, LeadState::Alive);
    assert_eq!(h.windows(), 1);
}

#[test]
fn a_lead_killed_before_its_first_message_starts_fresh_and_keeps_its_count() {
    let (h, pid) = started();
    let old = h.record("alpha");
    h.world
        .borrow_mut()
        .no_transcript
        .push(old.session_id.clone());
    h.world.borrow_mut().kill9(pid);
    let r = recover(&h);
    let Recovery::Resumed(lines) = r else {
        panic!("{r:?}")
    };
    assert!(lines[0].contains("no transcript"), "{lines:?}");
    let new = h.record("alpha");
    assert_ne!(new.session_id, old.session_id);
    assert_eq!(new.previous_sessions, vec![old.session_id]);
    assert_eq!(new.restarts.len(), 1, "counts toward the daily cap");
    assert_eq!(h.windows(), 1);
    let audit = crate::audit::read(&h.state());
    assert!(audit.iter().any(|l| l.action == "lead.fresh"), "{audit:?}");
}
