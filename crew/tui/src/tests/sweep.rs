//! `beagle crew sweep` against the fakes: retiring leads of closed
//! projects, bringing crashed leads back under the cap, and reporting what
//! crew doesn't own.

use super::lead::H;
use crate::lead::{retired_text, Actor, Ended, Finding, SweepOptions};
use crate::ports::{Presence, WindowSpec};
use crate::state::LeadState;

const WAIT: SweepOptions = SweepOptions {
    dry_run: false,
    wait: true,
};

impl H {
    pub(super) fn sweep(&self, opts: SweepOptions) -> Vec<Finding> {
        self.run(Actor::Sweep, |c| c.sweep(opts))
    }

    pub(super) fn close(&self, project: &str, status: &str) {
        let mut w = self.world.borrow_mut();
        w.projects.get_mut(project).unwrap().status = status.to_owned();
    }

    /// The retired records of `project`.
    pub(super) fn retired(&self, project: &str) -> Vec<crate::state::LeadRecord> {
        let dir = self.fx.path("state/leads/retired");
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("{project}-"))
            })
            .map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap())
            .collect()
    }
}

fn kinds(found: &[Finding]) -> Vec<(&str, &str)> {
    found.iter().map(|f| (f.subject.as_str(), f.kind)).collect()
}

#[test]
fn a_done_project_retires_its_lead_after_the_write_up() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let window = h.record("alpha").rex.window_id;
    h.close("alpha", "done");
    let found = h.sweep(WAIT);
    assert_eq!(kinds(&found), vec![("alpha", "retired")], "{found:?}");
    assert!(found[0].detail.contains("write-up done"), "{found:?}");
    let typed = h.typed();
    let ask = typed
        .iter()
        .position(|t| t.starts_with("[crew] The project is closed"))
        .unwrap();
    assert!(
        typed[ask].ends_with("`beagle crew ready alpha`."),
        "{typed:?}"
    );
    // alpha may write `personal`: the lessons go to the brain.
    assert!(
        typed[ask].contains("`beagle crew brain ls`")
            && typed[ask].contains("`crew brain write`")
            && typed[ask].contains("linked from an existing hub"),
        "{typed:?}"
    );
    assert!(typed[ask..].iter().any(|t| t == "/exit"), "{typed:?}");
    {
        let w = h.world.borrow();
        let win = &w.windows[&window];
        assert!(win.closed);
        assert_eq!(win.label, "alpha · retiring");
    }
    assert!(h.state().read_lead("alpha").unwrap().is_none());
    assert!(!h.state().ready_file("alpha").exists());
    let retired = h.retired("alpha");
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].state, LeadState::Retired);
    assert_eq!(retired[0].extra["retire"]["timed_out"], false);
    // Nothing left to sweep; scout's project is untouched.
    assert_eq!(h.sweep(WAIT), Vec::new());
    assert!(h.world.borrow().projects.contains_key("alpha"));
}

#[test]
fn a_retired_lead_is_told_to_the_manager_in_one_line() {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.start("alpha").unwrap();
    h.close("alpha", "done");
    h.sweep(WAIT);
    let manager = h.state().read_manager().unwrap().unwrap().rex.block_id;
    let told = |text: &str| {
        let w = h.world.borrow();
        w.typed.iter().any(|(b, t)| *b == manager && t == text)
    };
    let line = retired_text("alpha", "done", Ended::Ready);
    assert_eq!(
        line,
        "[crew] alpha finished: its lead wrote its lessons and retired. Nothing to start or \
         stop; tell the user in one line, together with anything else that needs them."
    );
    assert!(told(&line), "{:?}", h.typed());
    // A dropped project whose lead wasn't running: retired without a
    // write-up, and the manager hears that.
    h.start("beta").unwrap();
    h.world.borrow_mut().kill9(h.record("beta").pid.unwrap());
    h.close("beta", "dropped");
    h.run(Actor::Sweep, |c| c.retire("beta", true)).unwrap();
    assert!(told(&retired_text("beta", "dropped", Ended::NotRunning)));
}

#[test]
fn a_dropped_project_retires_its_lead_too() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.close("alpha", "dropped");
    let found = h.sweep(WAIT);
    assert_eq!(kinds(&found), vec![("alpha", "retired")], "{found:?}");
    assert_eq!(h.windows(), 0);
    // Retired twice in a day: the second record doesn't overwrite the first.
    h.close("alpha", "active");
    h.start("alpha").unwrap();
    h.close("alpha", "dropped");
    h.sweep(WAIT);
    assert_eq!(h.retired("alpha").len(), 2);
}

#[test]
fn a_lead_that_never_answers_is_stopped_after_retire_timeout() {
    let h = H::new("\n[leads]\nretire_timeout = \"10s\"\n");
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    {
        let mut w = h.world.borrow_mut();
        w.writes_handoff = None;
        w.ignores_exit = true;
    }
    h.close("alpha", "done");
    let found = h.sweep(WAIT);
    assert_eq!(kinds(&found), vec![("alpha", "retired")], "{found:?}");
    let detail = &found[0].detail;
    assert!(detail.contains("no answer after 10s"), "{detail}");
    assert!(detail.contains("SIGTERM"), "{detail}");
    assert!(!h.world.borrow().alive(pid));
    assert_eq!(h.retired("alpha")[0].extra["retire"]["timed_out"], true);
}

#[test]
fn without_waiting_retire_asks_once_then_finishes_on_a_later_sweep() {
    let h = H::new("\n[leads]\nretire_timeout = \"10s\"\n");
    h.start("alpha").unwrap();
    h.world.borrow_mut().writes_handoff = None;
    h.close("alpha", "done");
    let found = h.sweep(SweepOptions::default());
    assert_eq!(kinds(&found), vec![("alpha", "retiring")], "{found:?}");
    assert_eq!(h.record("alpha").state, LeadState::Retiring);
    let asks = || {
        h.typed()
            .iter()
            .filter(|t| t.starts_with("[crew] The project is closed"))
            .count()
    };
    let found = h.sweep(SweepOptions::default());
    assert_eq!(kinds(&found), vec![("alpha", "retiring")], "{found:?}");
    assert_eq!(asks(), 1, "asked once");
    // The lead answers: the next sweep retires it.
    let now = h.world.borrow().clock;
    h.state().mark_ready("alpha", now).unwrap();
    let found = h.sweep(SweepOptions::default());
    assert_eq!(kinds(&found), vec![("alpha", "retired")], "{found:?}");
}

#[test]
fn a_crashed_lead_is_resumed_with_its_exit_code() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    let found = h.sweep(WAIT);
    let session = h.record("alpha").session_id;
    assert_eq!(
        kinds(&found),
        vec![("alpha", "resumed"), (session.as_str(), "stale_presence")],
        "{found:?}"
    );
    let rec = h.record("alpha");
    assert_eq!(rec.state, LeadState::Alive);
    assert_eq!(rec.restarts.len(), 1);
    assert_eq!(rec.restarts[0].exit_code, Some(137));
    assert_eq!(rec.restarts[0].by, "sweep");
    // The dead process's presence file was removed; the old window too.
    assert_eq!(h.windows(), 1);
    let found = h.sweep(WAIT);
    assert_eq!(kinds(&found), vec![("alpha", "alive")], "{found:?}");
}

#[test]
fn the_daily_cap_leaves_a_crashed_lead_dead_and_reported() {
    let h = H::new("\n[leads]\nmax_restarts_per_day = 2\n");
    h.start("alpha").unwrap();
    for _ in 0..2 {
        h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
        assert_eq!(h.sweep(WAIT)[0].kind, "resumed");
    }
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    for _ in 0..2 {
        let found = h.sweep(WAIT);
        assert_eq!(kinds(&found)[0], ("alpha", "dead"), "{found:?}");
        assert!(
            found[0].detail.contains("max_restarts_per_day = 2"),
            "{found:?}"
        );
    }
    assert_eq!(h.record("alpha").state, LeadState::Dead);
    assert_eq!(h.record("alpha").restarts.len(), 2);
    // A day later it is resumed again.
    h.world.borrow_mut().clock += 86_400;
    assert_eq!(h.sweep(WAIT)[0].kind, "resumed");
}

#[test]
fn a_lead_that_exited_cleanly_or_was_stopped_is_left_down() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.world.borrow_mut().exit(h.record("alpha").pid.unwrap());
    let found = h.sweep(WAIT);
    assert_eq!(kinds(&found), vec![("alpha", "stopped")], "{found:?}");
    assert!(found[0].detail.contains("exit 0"), "{found:?}");
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    assert_eq!(h.sweep(WAIT)[0].kind, "stopped");
    assert_eq!(h.windows(), 0, "never resumed");
    // auto_resume off: a crash is reported, not resumed.
    let h = H::new("\n[leads]\nauto_resume = false\n");
    h.start("alpha").unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    let found = h.sweep(WAIT);
    assert!(found[0].detail.contains("auto_resume is off"), "{found:?}");
}

#[test]
fn orphans_and_strangers_are_reported_and_left_alone() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.world.borrow_mut().projects.remove("alpha");
    let stranger = h.world.borrow_mut().spawn("claude --name lead-zeta");
    h.world.borrow_mut().presences.push(Presence {
        pid: stranger,
        session_id: "11111111-2222-4333-8444-555555555555".to_owned(),
        name: Some("lead-zeta".to_owned()),
        cwd: Some("/tmp/zeta".to_owned()),
        file: "/fake/sessions/stranger.json".into(),
        idle_since: None,
    });
    let session = h.world.borrow().sessions[0].0.clone();
    let rex = crate::fakes::FakeRex(&h.world);
    crate::ports::Rex::new_window(
        &rex,
        &WindowSpec {
            session,
            label: "stray".to_owned(),
            cwd: "/tmp".into(),
            env: Vec::new(),
            argv: vec!["sh".to_owned()],
        },
    )
    .unwrap();
    let dry = h.sweep(SweepOptions {
        dry_run: true,
        wait: false,
    });
    let found = h.sweep(WAIT);
    assert_eq!(kinds(&dry), kinds(&found));
    assert_eq!(
        kinds(&found),
        vec![
            ("alpha", "orphan"),
            ("lead-zeta", "unknown_session"),
            ("stray", "unknown_window"),
        ],
        "{found:?}"
    );
    // Nothing was touched.
    assert_eq!(h.record("alpha").state, LeadState::Alive);
    assert!(h.world.borrow().alive(stranger));
    assert_eq!(h.windows(), 2);
}

#[test]
fn a_dry_run_changes_nothing() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.close("alpha", "done");
    let found = h.sweep(SweepOptions {
        dry_run: true,
        wait: true,
    });
    assert_eq!(kinds(&found), vec![("alpha", "would")], "{found:?}");
    assert_eq!(h.record("alpha").state, LeadState::Alive);
    assert_eq!(h.windows(), 1);
}

#[test]
fn a_dead_manager_is_reported_never_resumed_or_retired() {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    assert_eq!(h.sweep(WAIT), Vec::new(), "a live manager is not news");
    let pid = h.state().read_manager().unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    let found = h.sweep(WAIT);
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    assert_eq!(
        kinds(&found),
        vec![
            ("crew-manager-crew-test", "dead"),
            (session.as_str(), "stale_presence")
        ],
        "{found:?}"
    );
    assert!(!h.world.borrow().alive(pid));
    assert_eq!(h.windows(), 1, "its window is left as it is");
    assert!(h.state().read_manager().unwrap().is_some());
}
