//! Stopping a lead, and lines crew types into its pane.

use super::lead::H;
use crate::lead::Actor;
use crate::ports::Presence;
use crate::state::LeadState;

#[test]
fn stop_asks_for_the_handoff_then_exits_cleanly() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let report = h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    assert!(report[0].contains("handoff written"), "{report:?}");
    assert!(report[1].contains("lead stopped (exit 0)"), "{report:?}");
    let typed = h.typed();
    let ask = typed
        .iter()
        .position(|t| t.starts_with("[crew] Stopping"))
        .unwrap();
    let exit = typed.iter().position(|t| t == "/exit").unwrap();
    assert!(ask < exit && typed[exit - 1] == "<ctrl+u>", "{typed:?}");
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    assert_eq!(h.windows(), 0);
    // A stopped lead is resumed by `lead`.
    assert!(h.lead("alpha", false).unwrap()[0].contains("lead resumed"));
}

#[test]
fn stop_of_an_unresponsive_lead_times_out_then_terminates() {
    let h = H::new("\n[leads]\nstop_timeout = \"10s\"\n");
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    {
        let mut w = h.world.borrow_mut();
        w.writes_handoff = None;
        w.ignores_exit = true;
    }
    let report = h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    assert!(report[0].contains("no handoff after 10s"), "{report:?}");
    assert!(report[1].contains("SIGTERM"), "{report:?}");
    assert!(!h.world.borrow().alive(pid));
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    // Ignoring SIGTERM too: closing the window (SIGHUP) still ends it.
    h.lead("alpha", false).unwrap();
    h.world.borrow_mut().ignores_term = true;
    assert!(h.run(Actor::User, |c| c.stop("alpha", true)).is_ok());
    // A dead lead is just marked stopped, and its stale presence removed.
    h.lead("alpha", false).unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    let report = h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    assert!(report[0].contains("not running"), "{report:?}");
    assert_eq!(h.world.borrow().presences, Vec::<Presence>::new());
}

#[test]
fn a_line_left_in_the_input_box_is_sent_again() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.world.borrow_mut().swallow_enters = 2;
    let report = h.lead("alpha", false).unwrap();
    assert!(!report.iter().any(|l| l.contains("still in")), "{report:?}");
    assert_eq!(h.world.borrow().swallow_enters, 0);
    // Enter never lands: a warning, not a failure.
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.world.borrow_mut().swallow_enters = 99;
    let report = h.lead("alpha", false).unwrap();
    assert!(
        report
            .iter()
            .any(|l| l.contains("still in the lead's input box")),
        "{report:?}"
    );
}
