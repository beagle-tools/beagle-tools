//! Claude Code's trust prompt in the user's own terminal (a foreground
//! child on the TTY, ended with SIGTERM once trusted), and every window
//! crew opens brought to the front in the Rex app, or one line saying
//! where to look when the app's Remote Control is off.

use super::lead::H;
use crate::fakes::{UserAct, REMOTE_CONTROL_OFF};
use crate::lead::Actor;
use crate::state::LeadState;

fn on_tty(h: &H, untrusted: bool, act: Option<(u32, UserAct)>) {
    let mut w = h.world.borrow_mut();
    w.tty = true;
    w.untrusted = untrusted;
    w.user_acts = act;
}

#[test]
fn trusting_in_the_terminal_ends_claude_with_sigterm_and_carries_on() {
    let h = H::new("");
    on_tty(&h, true, Some((3, UserAct::Trust)));
    let report = h.start("alpha").unwrap();
    assert!(report[0].contains("lead started"), "{report:?}");
    assert_eq!(h.record("alpha").state, LeadState::Alive);
    let w = h.world.borrow();
    assert_eq!(w.foreground_runs.len(), 1, "one claude on the terminal");
    let (argv, cwd) = &w.foreground_runs[0];
    assert_eq!(argv.len(), 1, "plain claude, no prompt: {argv:?}");
    assert!(argv[0].ends_with("claude"), "{argv:?}");
    assert!(cwd.ends_with("alpha"), "{}", cwd.display());
    assert_eq!(w.terminated.len(), 1, "SIGTERM once trusted");
    assert!(!w.alive(w.terminated[0]));
    assert_eq!(w.terminal_restored, 1);
    assert!(w.foreground.is_none());
    assert!(!w.catching, "Ctrl-C acts as usual again");
    assert!(
        w.notices[0].contains("Yes, I trust this folder") && w.notices[0].contains("Ctrl-C"),
        "{:?}",
        w.notices
    );
    assert!(w.notices[1].starts_with("trusted "), "{:?}", w.notices);
    assert!(w.notices[1].ends_with("alpha"), "{:?}", w.notices);
    assert_eq!(
        w.notices.len(),
        2,
        "no click line for the window: {:?}",
        w.notices
    );
    // The lead's window then opens trusted, and is shown to the user.
    assert_eq!(w.open_windows().len(), 1);
    assert_eq!(w.shown, vec![h.record("alpha").rex.window_id]);
    drop(w);
    let typed = h.typed();
    assert!(
        typed
            .iter()
            .all(|t| t.starts_with("[crew]") || t == "\r" || t == "<enter>"),
        "crew wrote nothing to claude: {typed:?}"
    );
}

#[test]
fn no_exit_in_the_terminal_cancels_and_opens_no_window() {
    let h = H::new("");
    on_tty(&h, true, Some((2, UserAct::Decline)));
    let err = h.start("alpha").unwrap_err();
    assert!(
        err.contains("exited without trusting")
            && err.contains("`beagle crew start alpha` asks again"),
        "{err}"
    );
    assert!(!err.contains('\n'), "one line: {err}");
    let w = h.world.borrow();
    assert!(w.windows.is_empty(), "no Rex window");
    assert!(w.terminated.is_empty(), "it had exited by itself");
    assert_eq!(w.terminal_restored, 1);
    assert!(!w.catching);
    drop(w);
    assert!(h.state().read_lead("alpha").unwrap().is_none());
    assert_eq!(h.typed(), Vec::<String>::new());
}

#[test]
fn ctrl_c_in_the_terminal_ends_claude_and_restores_the_terminal() {
    let h = H::new("");
    on_tty(&h, true, Some((1, UserAct::Interrupt)));
    let err = h.start("alpha").unwrap_err();
    assert!(
        err.starts_with("cancelled;") && err.contains("`beagle crew start alpha` asks again"),
        "{err}"
    );
    let w = h.world.borrow();
    assert_eq!(w.terminated.len(), 1, "SIGTERM, never a key");
    assert!(!w.alive(w.terminated[0]));
    assert_eq!(w.terminal_restored, 1);
    assert!(w.windows.is_empty(), "{:?}", w.windows);
    assert!(!w.catching);
    assert!(w.typed.is_empty(), "{:?}", w.typed);
}

#[test]
fn a_dead_lead_resumed_from_the_terminal_asks_there_first() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    on_tty(&h, true, Some((0, UserAct::Decline)));
    let err = h.lead("alpha", false).unwrap_err();
    assert!(
        err.contains("`beagle crew start alpha` asks again"),
        "{err}"
    );
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    h.world.borrow_mut().user_acts = Some((1, UserAct::Trust));
    let report = h.lead("alpha", false).unwrap();
    assert!(report[0].contains("lead resumed"), "{report:?}");
    assert_eq!(h.world.borrow().foreground_runs.len(), 2);
}

#[test]
fn remote_control_off_prints_where_to_switch() {
    let h = H::new("");
    on_tty(&h, false, None);
    h.world.borrow_mut().remote_control_off = true;
    h.start("alpha").unwrap();
    let w = h.world.borrow();
    assert!(w.shown.is_empty(), "{:?}", w.shown);
    assert_eq!(
        w.notices,
        vec![
            "Switch Rex to session `crew-test`, window `alpha · 03 add-retry` (turn on Rex → \
             Settings → General → Remote Control to let crew do this)"
                .to_owned()
        ]
    );
    assert!(w.foreground_runs.is_empty(), "trusted: no prompt");
}

#[test]
fn remote_control_on_switches_the_app_to_the_window() {
    let h = H::new("");
    on_tty(&h, false, None);
    h.start("alpha").unwrap();
    let window = h.record("alpha").rex.window_id;
    assert_eq!(h.world.borrow().shown, vec![window.clone()]);
    assert!(
        h.world.borrow().notices.is_empty(),
        "{:?}",
        h.world.borrow().notices
    );
    // Focusing the live lead again from the terminal shows it too.
    h.start("alpha").unwrap();
    assert_eq!(h.world.borrow().shown, vec![window.clone(), window]);
}

#[test]
fn without_a_terminal_the_window_is_used_and_brought_forward() {
    // The manager's chat runs crew through Claude Code's Bash tool: no TTY.
    let h = H::new("");
    on_tty(&h, true, Some((3, UserAct::Trust)));
    h.world.borrow_mut().remote_control_off = true;
    h.run(Actor::Manager, |c| c.start("alpha", None)).unwrap();
    let w = h.world.borrow();
    assert!(w.foreground_runs.is_empty(), "never the manager's terminal");
    assert_eq!(w.notices.len(), 2, "{:?}", w.notices);
    assert!(
        w.notices[0].starts_with("Switch Rex to session `crew-test`, window `alpha"),
        "{:?}",
        w.notices
    );
    assert!(
        w.notices[1].contains("Yes, I trust this folder"),
        "{:?}",
        w.notices
    );
}

#[test]
fn without_a_terminal_remote_control_on_selects_the_trust_window() {
    let h = H::new("");
    on_tty(&h, true, Some((3, UserAct::Trust)));
    h.world.borrow_mut().tty = false;
    h.start("alpha").unwrap();
    let w = h.world.borrow();
    assert!(w.foreground_runs.is_empty(), "{:?}", w.foreground_runs);
    assert_eq!(w.shown, vec![h.record("alpha").rex.window_id]);
    assert_eq!(w.notices.len(), 1, "only the click line: {:?}", w.notices);
}

#[test]
fn the_rex_app_error_is_the_one_crew_matches() {
    assert!(REMOTE_CONTROL_OFF.contains("Remote Control"));
}
