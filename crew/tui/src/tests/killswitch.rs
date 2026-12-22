//! The kill switch and the limits crew enforces itself: `stop --all`,
//! `unstop`, `manager --stop`, `max_leads` on every path that brings a
//! lead up, and the lead role.

use serde_json::json;

use super::lead::H;
use crate::audit;
use crate::lead::{Actor, Recovery};
use crate::state::LeadState;

fn actions(h: &H) -> Vec<String> {
    audit::read(&h.state())
        .into_iter()
        .map(|l| format!("{} {}", l.action, l.result))
        .collect()
}

#[test]
fn stop_all_sets_stop_then_stops_every_lead_and_the_manager() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.start("beta").unwrap();
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    assert_eq!(h.windows(), 3);
    let report = h.run(Actor::User, |c| c.stop_all()).unwrap();
    assert!(report[0].starts_with("STOP set"), "{report:?}");
    assert!(h.state().stop_latched());
    assert_eq!(h.windows(), 0, "{report:?}");
    assert!(!h.world.borrow().procs.values().any(|p| p.alive));
    for p in ["alpha", "beta"] {
        assert_eq!(h.record(p).state, LeadState::Stopped);
    }
    let manager = h.state().read_manager().unwrap().unwrap();
    assert_eq!(manager.state, LeadState::Stopped);
    // Both leads were asked for their handoff, the manager wasn't.
    let asks = h
        .typed()
        .iter()
        .filter(|t| t.starts_with("[crew] Stopping"))
        .count();
    assert_eq!(asks, 2);
    let log = actions(&h);
    assert_eq!(log.iter().filter(|a| *a == "killswitch.on ok").count(), 1);
    assert_eq!(log.iter().filter(|a| *a == "lead.stop ok").count(), 2);
    assert!(log.contains(&"manager.stop ok".to_owned()), "{log:?}");
    assert!(log.last().unwrap() == "crew.stop_all ok", "{log:?}");
    // STOP was written before anything was stopped.
    let on = log.iter().position(|a| a == "killswitch.on ok").unwrap();
    let first_stop = log.iter().position(|a| a == "lead.stop ok").unwrap();
    assert!(on < first_stop, "{log:?}");
}

#[test]
fn under_stop_nothing_starts_or_resumes_until_unstop() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.run(Actor::User, |c| c.stop_all()).unwrap();
    for (what, result) in [
        ("start", h.start("alpha")),
        ("start new", h.start("beta")),
        ("lead", h.lead("alpha", false)),
        ("fresh", h.lead("alpha", true)),
        ("manager", h.run(Actor::User, |c| c.manager(false))),
    ] {
        let e = result.expect_err(what);
        assert!(e.contains("kill switch is on"), "{what}: {e}");
        assert!(e.contains("beagle crew unstop"), "{what}: {e}");
    }
    assert_eq!(h.windows(), 0);
    // The watcher's recovery leaves a dead lead dead too.
    h.state().clear_stop().unwrap();
    h.lead("alpha", false).unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.state().set_stop(0, "user").unwrap();
    let r = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    assert!(
        matches!(&r, Recovery::Dead(w) if w.contains("STOP")),
        "{r:?}"
    );
    let refused = audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action == "limit.refused" && l.detail["limit"] == "STOP")
        .count();
    assert_eq!(refused, 6);
    // Only the user clears it.
    for actor in [Actor::Lead, Actor::Manager, Actor::Watcher] {
        assert!(h.run(actor, |c| c.unstop()).is_err());
    }
    assert!(h.state().stop_latched());
    let report = h.run(Actor::User, |c| c.unstop()).unwrap();
    assert!(report[0].starts_with("STOP cleared"), "{report:?}");
    assert!(!h.state().stop_latched());
    assert!(actions(&h).contains(&"killswitch.off ok".to_owned()));
    assert!(h.lead("alpha", false).unwrap()[0].contains("lead resumed"));
}

#[test]
fn stop_all_stops_crew_sandbox_runs_and_reports_unknown_windows() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let mut rec = h.record("alpha");
    rec.extra.insert(
        "workers".to_owned(),
        json!([
            { "sandbox_id": "alpha-03-3f9a", "status": "running" },
            { "sandbox_id": "alpha-02-0c1d", "status": "done" },
        ]),
    );
    h.state().write_lead(&rec).unwrap();
    // A window crew didn't open.
    let session = rec.rex.session_id.clone();
    h.run(Actor::User, |c| {
        c.rex.new_window(&crate::ports::WindowSpec {
            session,
            label: "notes".to_owned(),
            cwd: "/".into(),
            env: Vec::new(),
            argv: vec!["sh".to_owned()],
        })
    })
    .unwrap();
    let report = h.run(Actor::User, |c| c.stop_all()).unwrap();
    assert_eq!(h.world.borrow().sandboxes_stopped, ["alpha-03-3f9a"]);
    assert!(
        report
            .iter()
            .any(|l| l.contains("left open") && l.contains("notes")),
        "{report:?}"
    );
    assert_eq!(h.windows(), 1, "the unknown window stays");
    assert!(actions(&h).contains(&"worker.stop ok".to_owned()));
    // ...and so does the session holding it.
    assert_eq!(h.world.borrow().killed_sessions, Vec::<String>::new());
    let last = audit::read(&h.state()).pop().unwrap();
    assert_eq!(last.detail["session_closed"], false);
}

#[test]
fn stop_all_closes_the_emptied_crew_session_by_its_recorded_id() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let session = h.record("alpha").rex.session_id;
    // Another Rex session, not crew's, stays untouched.
    h.world
        .borrow_mut()
        .sessions
        .push(("session:other".to_owned(), "work".to_owned()));
    let report = h.run(Actor::User, |c| c.stop_all()).unwrap();
    assert!(
        report.iter().any(|l| l == "Rex session `crew-test` closed"),
        "{report:?}"
    );
    let w = h.world.borrow();
    assert_eq!(w.killed_sessions, [session]);
    assert_eq!(
        w.sessions,
        [("session:other".to_owned(), "work".to_owned())]
    );
    drop(w);
    let last = audit::read(&h.state()).pop().unwrap();
    assert_eq!(last.action, "crew.stop_all");
    assert_eq!(last.detail["session_closed"], true);
    // After `unstop`, a start opens a new crew session.
    h.run(Actor::User, |c| c.unstop()).unwrap();
    h.lead("alpha", false).unwrap();
    assert_ne!(
        h.record("alpha").rex.session_id,
        h.world.borrow().killed_sessions[0]
    );
}

#[test]
fn stop_all_leaves_a_crew_labelled_session_it_never_recorded() {
    let h = H::new("");
    h.start("alpha").unwrap();
    // Crew's records point at one session; Rex's `crew-test` is another.
    let mut rec = h.record("alpha");
    rec.rex.session_id = "session:gone".to_owned();
    h.state().write_lead(&rec).unwrap();
    {
        let mut w = h.world.borrow_mut();
        let ours = w.sessions.remove(0);
        w.sessions.push(("session:stranger".to_owned(), ours.1));
    }
    let report = h.run(Actor::User, |c| c.stop_all()).unwrap();
    assert!(
        report.iter().any(|l| l.contains("not one crew recorded")),
        "{report:?}"
    );
    assert_eq!(h.world.borrow().killed_sessions, Vec::<String>::new());
}

#[test]
fn stop_all_and_manager_stop_are_refused_to_leads_and_the_manager() {
    let h = H::new("");
    h.start("alpha").unwrap();
    for actor in [Actor::Lead, Actor::Manager] {
        assert!(h.run(actor, |c| c.stop_all()).is_err());
        assert!(h.run(actor, |c| c.stop_manager()).is_err());
    }
    assert!(!h.state().stop_latched());
    assert_eq!(h.windows(), 1);
}

#[test]
fn manager_stop_is_clean_and_shows_stopped() {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let report = h.run(Actor::User, |c| c.stop_manager()).unwrap();
    assert!(
        report
            .last()
            .unwrap()
            .starts_with("manager stopped (exit 0)"),
        "{report:?}"
    );
    assert!(!h.typed().iter().any(|t| t.starts_with("[crew] Stopping")));
    assert_eq!(h.windows(), 0);
    let rec = h.state().read_manager().unwrap().unwrap();
    assert_eq!(rec.state, LeadState::Stopped);
    assert_eq!(
        h.run(Actor::User, |c| c.status()).unwrap().manager.state,
        "stopped"
    );
    assert!(actions(&h).contains(&"manager.stop ok".to_owned()));
    // `beagle crew manager` brings it back.
    assert!(h.run(Actor::User, |c| c.manager(false)).unwrap()[0].starts_with("manager resumed"));
}

#[test]
fn a_manager_closed_with_exit_shows_stopped_not_dead() {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let pid = h.state().read_manager().unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().exit(pid);
    assert_eq!(
        h.run(Actor::User, |c| c.status()).unwrap().manager.state,
        "stopped"
    );
    // The sweep records it.
    let found = h.run(Actor::Sweep, |c| {
        c.sweep(crate::lead::SweepOptions::default())
    });
    assert!(
        found
            .iter()
            .any(|f| f.kind == "stopped" && f.subject == "crew-manager-crew-test"),
        "{found:?}"
    );
    let rec = h.state().read_manager().unwrap().unwrap();
    assert_eq!(rec.state, LeadState::Stopped);
    // Rex closed the pane, so the exit code is gone: Claude's removed
    // presence file says it was a clean exit.
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let rec = h.state().read_manager().unwrap().unwrap();
    {
        let mut w = h.world.borrow_mut();
        w.exit(rec.pid.unwrap());
        w.blocks.remove(&rec.rex.block_id);
    }
    assert_eq!(
        h.run(Actor::User, |c| c.status()).unwrap().manager.state,
        "stopped"
    );
    // kill -9 is still dead.
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let pid = h.state().read_manager().unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    assert_eq!(
        h.run(Actor::User, |c| c.status()).unwrap().manager.state,
        "dead"
    );
}

#[test]
fn max_leads_holds_for_start_resume_lead_and_auto_resume() {
    let h = H::new("\n[limits]\nmax_leads = 1\n");
    h.start("alpha").unwrap();
    let e = h.start("beta").unwrap_err();
    assert!(e.contains("max_leads = 1"), "{e}");
    // A dead beta lead (started while alpha was down) can't come back
    // while alpha runs: not by start, lead, or the watcher.
    h.run(Actor::User, |c| c.stop("alpha", true)).unwrap();
    h.start("beta").unwrap();
    h.world.borrow_mut().kill9(h.record("beta").pid.unwrap());
    h.lead("alpha", false).unwrap();
    assert!(h.start("beta").unwrap_err().contains("max_leads"));
    assert!(h.lead("beta", false).unwrap_err().contains("max_leads"));
    let r = h.run(Actor::Watcher, |c| c.recover("beta")).unwrap();
    assert!(
        matches!(&r, Recovery::Dead(w) if w.contains("max_leads")),
        "{r:?}"
    );
    let live = h.world.borrow().procs.values().filter(|p| p.alive).count();
    assert_eq!(live, 1, "only alpha runs");
    let refused = audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action == "limit.refused" && l.detail["limit"] == "max_leads")
        .count();
    assert_eq!(refused, 4);
    // Focusing a live lead is never refused.
    assert!(h.lead("alpha", false).unwrap()[0].contains("focusing"));
}

#[test]
fn auto_resume_stops_at_the_daily_cap() {
    let h = H::new("");
    h.start("alpha").unwrap();
    for _ in 0..3 {
        h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
        let r = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
        assert!(matches!(r, Recovery::Resumed(_)), "{r:?}");
    }
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    let r = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    assert!(
        matches!(&r, Recovery::Dead(w) if w.contains("max_restarts_per_day")),
        "{r:?}"
    );
    assert!(audit::read(&h.state())
        .iter()
        .any(|l| l.action == "limit.refused" && l.detail["limit"] == "max_restarts_per_day"));
    // The user still can.
    assert!(h.lead("alpha", false).unwrap()[0].contains("lead resumed"));
}

#[test]
fn a_lead_may_not_start_resume_or_open_the_manager() {
    let h = H::new("");
    for result in [
        h.run(Actor::Lead, |c| c.start("alpha", None)),
        h.run(Actor::Lead, |c| c.lead("alpha", false)),
        h.run(Actor::Lead, |c| c.manager(false)),
    ] {
        let e = result.unwrap_err();
        assert!(e.contains("a lead may not"), "{e}");
    }
    assert_eq!(h.windows(), 0);
    let role = audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action == "limit.refused" && l.detail["limit"] == "role")
        .inspect(|l| assert_eq!(l.actor.kind, "lead"))
        .count();
    assert_eq!(role, 3);
}

#[test]
fn a_lead_creating_the_crew_session_leaves_no_empty_window() {
    let h = H::new("");
    h.start("alpha").unwrap();
    {
        let w = h.world.borrow();
        assert_eq!(w.sessions.len(), 1);
        let open = w.open_windows();
        assert_eq!(open.len(), 1, "no placeholder window");
        assert_eq!(open[0].label, "alpha · 03 add-retry");
    }
    // The manager then joins the same session as a second window.
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let w = h.world.borrow();
    assert_eq!(w.sessions.len(), 1);
    let labels: Vec<_> = w.open_windows().iter().map(|x| x.label.clone()).collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert!(labels.contains(&"manager".to_owned()));
}
