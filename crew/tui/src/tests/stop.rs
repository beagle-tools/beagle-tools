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

#[test]
fn identity_reads_the_program_and_the_session_id() {
    use crate::lead::identity::{is_session, runs_claude};
    use std::path::Path;
    let bin = Path::new("/Users/me/My Tools/claude");
    let id = "9b2c0000-0000-4000-8000-000000000001";
    for (cmd, ours) in [
        (
            format!("/Users/me/My Tools/claude --session-id {id} --name lead-a"),
            true,
        ),
        (format!("/opt/bin/claude --resume {id}"), true),
        (format!("claude --resume={id}"), true),
        (
            format!("/x/claude-code/bin/claude.exe --session-id {id}"),
            true,
        ),
        (format!("/usr/bin/node /opt/bin/claude --resume {id}"), true),
        (
            format!("node /Users/me/My Tools/claude --resume {id}"),
            true,
        ),
        (
            format!("less /Users/me/.claude/projects/p/{id}.jsonl"),
            false,
        ),
        (format!("grep -r {id} /Users/me/.claude"), false),
        (format!("vim {id}"), false),
        (
            "claude --resume 9b2c0000-0000-4000-8000-000000000002".to_owned(),
            false,
        ),
        (format!("node /srv/app.js --session-id {id}"), false),
    ] {
        assert_eq!(is_session(&cmd, bin, id), ours, "{cmd}");
    }
    assert!(runs_claude("claude --resume", bin));
    assert!(!runs_claude("sleep 60", bin));
    assert!(!runs_claude("", bin));
}

#[test]
fn a_stale_presence_file_on_a_reused_pid_is_left_alone() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    let old = rec.pid.unwrap();
    // The lead is kill -9ed; its presence file stays, and the pid is
    // reused by an unrelated process.
    let stranger = {
        let mut w = h.world.borrow_mut();
        w.kill9(old);
        let pid = w.spawn("vim notes.md");
        w.presences.iter_mut().find(|p| p.pid == old).unwrap().pid = pid;
        pid
    };
    assert_eq!(h.run(Actor::User, |c| c.alive(&rec)), None);
    let report = h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    assert!(report[0].contains("not running"), "{report:?}");
    let w = h.world.borrow();
    assert!(w.alive(stranger), "the unrelated process is not signalled");
    assert_eq!(w.terminated, Vec::<u32>::new());
    assert!(w.presences.is_empty(), "the stale presence file is removed");
}

#[test]
fn a_pgrep_match_that_is_not_claude_is_not_a_live_lead() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    let less = {
        let mut w = h.world.borrow_mut();
        w.kill9(rec.pid.unwrap());
        w.presences.clear();
        w.spawn(&format!(
            "less /home/.claude/projects/a/{}.jsonl",
            rec.session_id
        ))
    };
    assert_eq!(h.run(Actor::User, |c| c.alive(&rec)), None);
    // So it resumes, and the pager is never touched.
    assert!(h.lead("alpha", false).unwrap()[0].contains("lead resumed"));
    assert!(h.world.borrow().alive(less));
    // A real twin (`claude --resume <id>` outside crew) still counts.
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.world.borrow_mut().presences.clear();
    let twin = h
        .world
        .borrow_mut()
        .spawn(&format!("claude --resume {}", rec.session_id));
    assert_eq!(h.run(Actor::User, |c| c.alive(&rec)), Some(twin));
}

#[test]
fn sigterm_is_skipped_and_audited_for_a_pid_that_is_not_the_session() {
    let h = H::new("\n[leads]\nstop_timeout = \"10s\"\n");
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    {
        let mut w = h.world.borrow_mut();
        w.writes_handoff = None;
        w.ignores_exit = true;
        // The block's pid now runs something crew can't attribute.
        w.procs.get_mut(&pid).unwrap().argv = "sleep 999".to_owned();
    }
    let report = h.run(Actor::User, |c| c.stop("alpha", true)).unwrap();
    assert!(
        report.iter().any(|l| l.contains("not sending SIGTERM")),
        "{report:?}"
    );
    assert_eq!(h.world.borrow().terminated, Vec::<u32>::new());
    let skipped: Vec<_> = crate::audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action == "sigterm.skipped")
        .collect();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].result, "refused");
    assert_eq!(skipped[0].detail["pid"], pid);
    // The lead's own claude is still sent SIGTERM.
    h.lead("alpha", false).unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.run(Actor::User, |c| c.stop("alpha", true)).unwrap();
    assert_eq!(h.world.borrow().terminated, [pid]);
}
