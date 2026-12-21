//! `beagle crew refresh` (task 26): the handoff, the stop path, then a
//! fresh session; a lead without a handoff runs on as it was.

use std::ffi::OsString;

use super::lead::H;
use crate::cli::{parse, Command};
use crate::lead::{carry_on_text, Actor, Refreshed};
use crate::ports::ScoutRow;
use crate::state::LeadState;
use crate::watch::refresh::Status;

#[test]
fn refresh_hands_off_stops_then_starts_a_new_session() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let old = h.record("alpha");
    // Mid-turn: not now.
    let busy = h.run(Actor::User, |c| c.refresh_lead("alpha"));
    assert_eq!(busy, Refreshed::Busy("mid-turn".to_owned()));
    h.make_idle(Some("alpha"));
    let report = h
        .run(Actor::User, |c| c.refresh_cmd(Some("alpha")))
        .unwrap();
    assert!(
        report.iter().any(|l| l.contains("handoff written")),
        "{report:?}"
    );
    let new = h.record("alpha");
    assert_ne!(new.session_id, old.session_id);
    assert!(new.previous_sessions.contains(&old.session_id));
    assert_eq!(new.state, LeadState::Alive);
    let typed = h.typed();
    let at = |needle: &str| typed.iter().rposition(|t| t.starts_with(needle)).unwrap();
    assert!(at("[crew] Stopping") < at("/exit"));
    assert!(
        at("/exit") < at("[crew] You are the lead for alpha"),
        "the new brief"
    );
    let audit = std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap();
    for action in ["\"refresh.lead\"", "\"lead.stop\"", "\"lead.fresh\""] {
        assert!(audit.contains(action), "{action}");
    }
}

#[test]
fn a_lead_without_a_handoff_is_left_running_and_the_manager_told() {
    let h = H::new("");
    h.up(&["alpha"]);
    h.world.borrow_mut().writes_handoff = None;
    h.upgrade_now();
    h.make_idle(Some("alpha"));
    h.refresh_step();
    let old = h.record("alpha");
    let e = h.finish_refresh(Some("alpha")).unwrap_err();
    assert!(e.contains("no handoff within 300s"), "{e}");
    let now = h.record("alpha");
    assert_eq!(now.session_id, old.session_id, "not stopped");
    assert_eq!(now.state, LeadState::Alive);
    assert!(h.run(Actor::User, |c| c.alive(&now)).is_some());
    assert!(h.typed().contains(&carry_on_text()));
    assert!(!h.typed().iter().any(|t| t == "/exit"));
    assert_eq!(h.item_of("alpha").status, Status::Failed);
    h.refresh_step();
    let line = h
        .typed()
        .into_iter()
        .find(|t| t.contains("[crew] refresh:"))
        .unwrap();
    assert!(
        line.contains("alpha's lead wasn't refreshed (no handoff"),
        "{line}"
    );
    let audit = std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap();
    assert!(audit.contains("\"refresh.lead\"") && audit.contains("\"error\""));
}

#[test]
fn only_the_watcher_and_the_user_refresh() {
    let h = H::new("");
    h.up(&["alpha"]);
    h.make_idle(Some("alpha"));
    for actor in [Actor::Lead, Actor::Manager] {
        let Refreshed::Failed(e) = h.run(actor, |c| c.refresh_lead("alpha")) else {
            panic!("{actor:?} refreshed");
        };
        assert!(e.contains("may not run `beagle crew refresh`"), "{e}");
        assert!(matches!(
            h.run(actor, |c| c.refresh_manager("hi")),
            Refreshed::Failed(_)
        ));
    }
    let tmp = tempfile::tempdir().unwrap();
    let state = crate::state::StateDir::new(tmp.path());
    let cmd = Command::Refresh {
        project: Some("alpha".to_owned()),
    };
    for actor in [Actor::Lead, Actor::Manager] {
        assert!(crate::authority::authorize(&cmd, actor, Some(&state)).is_err());
    }
    for actor in [Actor::User, Actor::Watcher] {
        assert!(crate::authority::authorize(&cmd, actor, Some(&state)).is_ok());
    }
    assert!(crate::rules::BASE_DENY.contains(&"Bash(beagle crew refresh:*)"));
}

#[test]
fn a_stopped_lead_or_no_manager_is_skipped() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.run(Actor::User, |c| c.stop("alpha", true)).unwrap();
    assert!(matches!(
        h.run(Actor::Watcher, |c| c.refresh_lead("alpha")),
        Refreshed::Skipped(_)
    ));
    assert!(matches!(
        h.run(Actor::Watcher, |c| c.refresh_manager("hi")),
        Refreshed::Skipped(_)
    ));
}

/// Scout says every one of `project`'s tasks is closed; the project
/// itself is still open.
pub(super) fn all_tasks_closed(h: &H, project: &str) {
    h.world.borrow_mut().rows.push(ScoutRow {
        id: project.to_owned(),
        status: "active".to_owned(),
        tasks_closed: 26,
        tasks_total: 26,
        ..ScoutRow::default()
    });
}

#[test]
fn a_lead_whose_tasks_are_all_closed_is_not_refreshed() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.make_idle(Some("alpha"));
    all_tasks_closed(&h, "alpha");
    let old = h.record("alpha");
    assert_eq!(
        h.run(Actor::Watcher, |c| c.refresh_lead("alpha")),
        Refreshed::Skipped("its project has no open tasks".to_owned())
    );
    assert_eq!(h.record("alpha").session_id, old.session_id);
    assert!(!h.typed().iter().any(|t| t.starts_with("[crew] Stopping")));
}

#[test]
fn refresh_parses() {
    let p = |args: &[&str]| parse(args.iter().map(OsString::from).collect());
    assert_eq!(
        p(&["refresh", "alpha"]),
        Ok(Command::Refresh {
            project: Some("alpha".to_owned())
        })
    );
    assert_eq!(
        p(&["refresh", "--manager"]),
        Ok(Command::Refresh { project: None })
    );
    for bad in [
        &["refresh"][..],
        &["refresh", "a", "b"],
        &["refresh", "--now"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}

/// Makes `project`'s recorded session look started on an older role prompt.
fn age_prompt(h: &H, project: &str) {
    let mut rec = h.record(project);
    rec.role_prompt_sha256 = "0".repeat(64);
    h.state().write_lead(&rec).unwrap();
}

#[test]
fn a_stopped_lead_whose_rules_changed_starts_fresh() {
    for via_start in [false, true] {
        let h = H::new("");
        h.start("alpha").unwrap();
        h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
        age_prompt(&h, "alpha");
        let old = h.record("alpha").session_id;
        let report = if via_start {
            h.start("alpha").unwrap()
        } else {
            h.lead("alpha", false).unwrap()
        };
        assert!(
            report[0].contains("role prompt changed") && report[0].contains("new session"),
            "{report:?}"
        );
        assert!(
            !report.iter().any(|l| l.starts_with("warning:")),
            "{report:?}"
        );
        let new = h.record("alpha");
        assert_ne!(new.session_id, old);
        assert_eq!(new.previous_sessions, vec![old]);
        assert_eq!(new.state, LeadState::Alive);
        let audit = std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap();
        let fresh = audit
            .lines()
            .find(|l| l.contains("\"lead.fresh\""))
            .unwrap();
        assert!(fresh.contains("role prompt changed"), "{fresh}");
    }
}

#[test]
fn a_stopped_lead_on_the_same_rules_or_a_crashed_one_is_resumed() {
    // Stopped, prompt unchanged: resumed.
    let h = H::new("");
    h.start("alpha").unwrap();
    h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    let old = h.record("alpha").session_id;
    let report = h.lead("alpha", false).unwrap();
    assert!(report[0].contains("resumed"), "{report:?}");
    assert_eq!(h.record("alpha").session_id, old);
    // Crashed (no stop path, no handoff), prompt changed: resumed, warned.
    let h = H::new("");
    h.start("alpha").unwrap();
    age_prompt(&h, "alpha");
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    let old = h.record("alpha").session_id;
    let report = h.lead("alpha", false).unwrap();
    assert!(report[0].contains("resumed"), "{report:?}");
    assert!(
        report
            .iter()
            .any(|l| l.contains("warning: the lead role prompt changed")),
        "{report:?}"
    );
    assert_eq!(h.record("alpha").session_id, old);
}
