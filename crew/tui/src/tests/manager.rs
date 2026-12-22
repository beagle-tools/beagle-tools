//! `beagle crew manager` against the fakes: start, focus, resume, fresh,
//! and never a twin.

use super::lead::H;
use crate::fakes::flag;
use crate::lead::Actor;
use crate::ports::Presence;
use crate::state::LeadState;

fn manager(h: &H, fresh: bool) -> Result<Vec<String>, String> {
    h.run(Actor::User, |c| c.manager(fresh))
}

fn manager_record(h: &H) -> crate::state::LeadRecord {
    h.state().read_manager().unwrap().unwrap()
}

#[test]
fn the_manager_starts_as_the_first_window_of_a_new_crew_session() {
    let h = H::new("");
    let report = manager(&h, false).unwrap();
    assert!(report[0].starts_with("manager started"), "{report:?}");
    let rec = manager_record(&h);
    assert_eq!(rec.state, LeadState::Alive);
    assert_eq!(rec.name, "crew-manager-crew-test");
    assert_eq!(rec.window_label, "manager");
    assert_eq!(
        (rec.model.as_str(), rec.effort.as_deref()),
        ("claude-sonnet-4-5", Some("medium"))
    );
    assert_eq!(
        rec.dir,
        std::fs::canonicalize(h.fx.path("state/manager")).unwrap()
    );
    assert!(h.state().lead_projects().is_empty(), "not a lead");
    let w = h.world.borrow();
    assert_eq!(w.sessions.len(), 1, "{:?}", w.sessions);
    let win = w.open_windows()[0].clone();
    assert_eq!(w.open_windows().len(), 1, "no placeholder window");
    assert_eq!(win.label, "manager");
    let argv = &win.spec.argv;
    assert_eq!(flag(argv, "--session-id"), Some(rec.session_id.as_str()));
    assert_eq!(flag(argv, "--name"), Some("crew-manager-crew-test"));
    assert_eq!(flag(argv, "--model"), Some("claude-sonnet-4-5"));
    assert_eq!(flag(argv, "--effort"), Some("medium"));
    let prompt = flag(argv, "--append-system-prompt-file").unwrap();
    let text = std::fs::read_to_string(prompt).unwrap();
    assert!(text.contains("beagle crew --json"), "manager prompt");
    assert!(text.starts_with("# You are crew-manager-crew-test, the crew manager"));
    let deny = flag(argv, "--disallowedTools").unwrap();
    assert!(deny.split(',').any(|r| r == "Edit"), "{deny}");
    let env = |k: &str| {
        win.spec
            .env
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(env("BEAGLE_CREW_ROLE").as_deref(), Some("manager"));
    assert_eq!(env("BEAGLE_CREW_PROJECT"), None);
    assert!(env("BEAGLE_CREW_CONFIG").unwrap().ends_with("crew.toml"));
    assert_eq!(env("BEAGLE_CREW_REX_SESSION").as_deref(), Some("crew-test"));
}

#[test]
fn the_manager_folder_comes_from_roles_manager_dir() {
    let h = H::new("");
    let toml = h.fx.toml().replace(
        "effort = \"medium\"",
        &format!(
            "effort = \"medium\"\ndir = \"{}\"",
            h.fx.path("mgr").display()
        ),
    );
    let h2 = H::with_toml(h, &toml);
    manager(&h2, false).unwrap();
    assert_eq!(
        manager_record(&h2).dir,
        std::fs::canonicalize(h2.fx.path("mgr")).unwrap()
    );
}

#[test]
fn a_second_call_focuses_the_live_manager() {
    let h = H::new("");
    manager(&h, false).unwrap();
    let report = manager(&h, false).unwrap();
    assert!(report[0].contains("manager is alive"), "{report:?}");
    assert_eq!(h.windows(), 1);
    let rec = manager_record(&h);
    assert_eq!(h.world.borrow().focused, vec![rec.rex.window_id]);
}

#[test]
fn a_dead_manager_is_resumed_with_the_same_session() {
    let h = H::new("");
    manager(&h, false).unwrap();
    let before = manager_record(&h);
    h.world.borrow_mut().kill9(before.pid.unwrap());
    let report = manager(&h, false).unwrap();
    assert!(report[0].starts_with("manager resumed"), "{report:?}");
    let after = manager_record(&h);
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(after.restarts.len(), 1);
    assert_eq!(h.windows(), 1, "the old window is closed");
    let w = h.world.borrow();
    let argv = &w.open_windows()[0].spec.argv;
    assert_eq!(flag(argv, "--resume"), Some(before.session_id.as_str()));
    assert_eq!(flag(argv, "--name"), Some("crew-manager-crew-test"));
    assert_eq!(flag(argv, "--append-system-prompt-file"), None);
}

#[test]
fn a_live_manager_is_never_resumed_whichever_signal_says_so() {
    let h = H::new("");
    manager(&h, false).unwrap();
    let rec = manager_record(&h);
    {
        // The block's process is gone, but a stray `--resume` of the same
        // session runs elsewhere.
        let mut w = h.world.borrow_mut();
        w.kill9(rec.pid.unwrap());
        w.spawn(&format!("claude --resume {}", rec.session_id));
    }
    let report = manager(&h, false).unwrap();
    assert!(report[0].contains("manager is alive"), "{report:?}");
    assert!(manager(&h, true).unwrap_err().contains("is running"));
}

#[test]
fn a_foreign_session_named_crew_manager_is_refused() {
    let h = H::new("");
    {
        let mut w = h.world.borrow_mut();
        let pid = w.spawn("claude --name crew-manager-crew-test");
        w.presences.push(Presence {
            pid,
            session_id: "someone-else".to_owned(),
            name: Some("crew-manager-crew-test".to_owned()),
            cwd: Some("/elsewhere".to_owned()),
            file: "/fake/sessions/x.json".into(),
            idle_since: None,
        });
    }
    let err = manager(&h, false).unwrap_err();
    assert!(
        err.contains("already named `crew-manager-crew-test`"),
        "{err}"
    );
    assert_eq!(h.windows(), 0);
}

#[test]
fn fresh_replaces_a_dead_managers_session() {
    let h = H::new("");
    manager(&h, false).unwrap();
    let old = manager_record(&h);
    h.world.borrow_mut().kill9(old.pid.unwrap());
    let report = manager(&h, true).unwrap();
    assert!(report[0].starts_with("manager started"), "{report:?}");
    let new = manager_record(&h);
    assert_ne!(new.session_id, old.session_id);
    assert_eq!(new.previous_sessions, vec![old.session_id]);
}

#[test]
fn the_stop_latch_refuses_the_manager_too() {
    let h = H::new("");
    std::fs::create_dir_all(h.fx.path("state")).unwrap();
    std::fs::write(h.fx.path("state/STOP"), "").unwrap();
    assert!(manager(&h, false).unwrap_err().contains("kill switch"));
}

#[test]
fn leads_and_the_manager_share_one_rex_session() {
    let h = H::new("");
    h.start("alpha").unwrap();
    manager(&h, false).unwrap();
    let w = h.world.borrow();
    assert_eq!(w.sessions.len(), 1);
    let labels: Vec<&str> = w.open_windows().iter().map(|w| w.label.as_str()).collect();
    assert!(labels.contains(&"manager"), "{labels:?}");
    assert!(labels.contains(&"alpha · 03 add-retry"), "{labels:?}");
}

#[test]
fn only_the_users_crew_names_its_manager_crew_manager() {
    assert_eq!(crate::names::manager_name("crew"), "crew-manager");
    assert_eq!(
        crate::names::manager_name("crew-test"),
        "crew-manager-crew-test"
    );
    // A lead in another crew (here `crew-test`) sends its notes to that
    // crew's manager, never to the user's `crew-manager`.
    let h = H::new("");
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    let prompt = std::fs::read_to_string(&rec.role_prompt_file).unwrap();
    assert!(
        prompt.contains("`SendMessage` to `crew-manager-crew-test`"),
        "{prompt}"
    );
    assert!(prompt.contains("[crew req r7f2a from crew-manager-crew-test]"));
    assert!(!prompt.contains("`crew-manager`"), "{prompt}");
}
