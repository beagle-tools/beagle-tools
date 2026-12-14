//! A lead's lifecycle against the fakes: start, focus, resume, fresh, stop.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use super::Fixture;
use crate::config::Config;
use crate::fakes::{flag, FakeHost, FakeRex, FakeScout, World};
use crate::lead::{Actor, Crew, Report, Timing};
use crate::ports::{Presence, ScoutProject};
use crate::state::{LeadState, StateDir};

pub(super) struct H {
    pub(super) fx: Fixture,
    pub(super) world: RefCell<World>,
    config: Config,
    path: PathBuf,
}

impl H {
    pub(super) fn new(extra: &str) -> Self {
        let fx = Fixture::new();
        let path = fx.write(&(fx.toml() + extra));
        let config = crate::config::load(&path).unwrap();
        let world = World::new();
        for (slug, task) in [("alpha", Some("03-add-retry")), ("beta", None)] {
            world.borrow_mut().projects.insert(
                slug.to_owned(),
                ScoutProject {
                    status: "active".to_owned(),
                    current_task: task.map(str::to_owned),
                },
            );
        }
        std::fs::create_dir_all(fx.path("beta")).unwrap();
        world.borrow_mut().writes_handoff = Some(fx.path("state"));
        Self {
            fx,
            world,
            config,
            path,
        }
    }

    /// The same harness with crew.toml replaced by `toml`.
    pub(super) fn with_toml(mut self, toml: &str) -> Self {
        self.path = self.fx.write(toml);
        self.config = crate::config::load(&self.path).unwrap();
        self
    }

    pub(super) fn state(&self) -> StateDir {
        StateDir::new(self.fx.path("state"))
    }

    pub(super) fn run<R>(&self, actor: Actor, f: impl FnOnce(&Crew<'_>) -> R) -> R {
        let (rex, host, scout) = (
            FakeRex(&self.world),
            FakeHost(&self.world),
            FakeScout(&self.world),
        );
        let crew = Crew {
            config: &self.config,
            config_path: &self.path,
            state: self.state(),
            rex: &rex,
            host: &host,
            scout: &scout,
            rex_label: "crew-test".to_owned(),
            actor,
            timing: Timing {
                ready: Duration::from_secs(3),
                poll: Duration::from_millis(300),
                exit: Duration::from_secs(1),
            },
        };
        f(&crew)
    }

    pub(super) fn start(&self, project: &str) -> Result<Report, String> {
        let dir = (project == "beta").then(|| self.fx.path("beta"));
        self.run(Actor::User, |c| c.start(project, dir.as_deref()))
    }

    pub(super) fn lead(&self, project: &str, fresh: bool) -> Result<Report, String> {
        self.run(Actor::User, |c| c.lead(project, fresh))
    }

    pub(super) fn record(&self, project: &str) -> crate::state::LeadRecord {
        self.state().read_lead(project).unwrap().unwrap()
    }

    pub(super) fn windows(&self) -> usize {
        self.world.borrow().open_windows().len()
    }

    pub(super) fn typed(&self) -> Vec<String> {
        self.world
            .borrow()
            .typed
            .iter()
            .map(|(_, t)| t.clone())
            .collect()
    }
}

#[test]
fn a_fresh_start_opens_one_named_window_and_records_it() {
    let h = H::new("");
    let report = h.start("alpha").unwrap();
    assert!(report[0].contains("lead started"), "{report:?}");
    let rec = h.record("alpha");
    assert_eq!(rec.state, LeadState::Alive);
    assert_eq!(rec.name, "lead-alpha");
    assert_eq!(rec.window_label, "alpha · 03 add-retry");
    assert_eq!(
        (rec.model.as_str(), rec.effort.as_deref()),
        ("opus", Some("high"))
    );
    assert_eq!(rec.role_prompt_sha256.len(), 64);
    let w = h.world.borrow();
    let win = w.open_windows()[0].clone();
    assert_eq!(
        w.sessions,
        vec![(win.session.clone(), "crew-test".to_owned())]
    );
    assert_eq!(win.label, "alpha · 03 add-retry");
    let argv = &win.spec.argv;
    assert!(argv[0].ends_with("/claude"), "absolute claude: {argv:?}");
    assert_eq!(flag(argv, "--session-id"), Some(rec.session_id.as_str()));
    assert_eq!(flag(argv, "--name"), Some("lead-alpha"));
    assert_eq!(flag(argv, "--model"), Some("opus"));
    assert_eq!(flag(argv, "--effort"), Some("high"));
    assert_eq!(
        flag(argv, "--append-system-prompt-file").map(PathBuf::from),
        Some(rec.role_prompt_file.clone())
    );
    assert!(flag(argv, "--disallowedTools")
        .unwrap()
        .contains("Bash(git push --force:*)"));
    let env: Vec<String> = win
        .spec
        .env
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    assert!(env.contains(&"BEAGLE_CREW_ROLE=lead".to_owned()), "{env:?}");
    assert!(env.contains(&"GIT_CONFIG_KEY_0=core.hooksPath".to_owned()));
    let state_env = format!("BEAGLE_CREW_STATE={}", h.fx.path("state").display());
    assert!(env.contains(&state_env), "{env:?}");
    assert!(env.contains(&"CLAUDE_CODE_SUBAGENT_MODEL=haiku".to_owned()));
    let hook = std::fs::read_to_string(h.fx.path("state/githooks/pre-push")).unwrap();
    assert!(hook.contains("REFUSE_FORCE='1'"));
    assert_eq!(
        w.attached,
        vec![(
            "alpha".to_owned(),
            "03-add-retry".to_owned(),
            rec.session_id.clone()
        )]
    );
    drop(w);
    assert_eq!(
        h.typed(),
        vec![crate::lead::brief_text("alpha"), "<enter>".to_owned()]
    );
}

#[test]
fn a_second_start_focuses_the_live_lead_and_never_makes_a_twin() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let first = h.record("alpha").session_id;
    let report = h.start("alpha").unwrap();
    assert!(report[0].contains("focusing"), "{report:?}");
    assert_eq!(h.windows(), 1);
    assert_eq!(h.record("alpha").session_id, first);
    assert_eq!(h.world.borrow().focused.len(), 1);
}

#[test]
fn a_dead_lead_is_resumed_with_its_session_model_and_effort() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    h.world.borrow_mut().kill9(rec.pid.unwrap());
    let report = h.lead("alpha", false).unwrap();
    assert!(report[0].contains("lead resumed"), "{report:?}");
    let w = h.world.borrow();
    let open = w.open_windows();
    assert_eq!(open.len(), 1, "the old window is closed");
    let argv = &open[0].spec.argv;
    assert_eq!(flag(argv, "--resume"), Some(rec.session_id.as_str()));
    assert_eq!(flag(argv, "--model"), Some("opus"));
    assert_eq!(flag(argv, "--effort"), Some("high"));
    assert_eq!(flag(argv, "--session-id"), None);
    assert_eq!(flag(argv, "--append-system-prompt-file"), None);
    drop(w);
    let after = h.record("alpha");
    assert_eq!(after.state, LeadState::Alive);
    assert_eq!(after.restarts.len(), 1);
    assert_eq!(after.restarts[0].by, "user");
    assert!(h.typed().contains(&crate::lead::restart_text()));
    // `start` on a dead lead resumes too.
    h.world.borrow_mut().kill9(after.pid.unwrap());
    assert!(h.start("alpha").unwrap()[0].contains("lead resumed"));
}

#[test]
fn a_live_lead_is_never_resumed_whichever_signal_says_so() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let rec = h.record("alpha");
    assert!(h.lead("alpha", false).unwrap()[0].contains("focusing"));
    // Block and presence gone, but a process still uses the session id.
    {
        let mut w = h.world.borrow_mut();
        w.kill9(rec.pid.unwrap());
        w.presences.clear();
        w.spawn(&format!("claude -p --resume {}", rec.session_id));
    }
    let report = h.lead("alpha", false).unwrap();
    assert!(report[0].contains("alive"), "{report:?}");
    assert_eq!(h.windows(), 1);
}

#[test]
fn max_leads_is_enforced() {
    let h = H::new("\n[limits]\nmax_leads = 1\n");
    h.start("alpha").unwrap();
    let err = h.start("beta").unwrap_err();
    assert!(err.contains("max_leads = 1"), "{err}");
    assert_eq!(h.windows(), 1);
}

#[test]
fn missing_closed_and_badly_named_projects_are_refused() {
    let h = H::new("");
    assert!(h.start("nope").unwrap_err().contains("no scout project"));
    h.world
        .borrow_mut()
        .projects
        .get_mut("alpha")
        .unwrap()
        .status = "done".to_owned();
    assert!(h.start("alpha").unwrap_err().contains("is done"));
    assert!(h.start("Alpha").unwrap_err().contains("not a project slug"));
    assert!(
        h.start("beta").is_ok(),
        "an unlisted project with --dir starts"
    );
    assert_eq!(h.windows(), 1);
}

#[test]
fn the_stop_latch_refuses_starts_and_resumes() {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    std::fs::write(h.fx.path("state/STOP"), "").unwrap();
    assert!(h.start("beta").unwrap_err().contains("kill switch"));
    assert!(h.lead("alpha", false).unwrap_err().contains("kill switch"));
}

#[test]
fn fresh_replaces_the_session_and_keeps_the_old_id() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let old = h.record("alpha");
    let report = h.lead("alpha", true).unwrap();
    assert!(
        report.iter().any(|l| l.contains("handoff written")),
        "{report:?}"
    );
    let new = h.record("alpha");
    assert_ne!(new.session_id, old.session_id);
    assert_eq!(new.previous_sessions, vec![old.session_id.clone()]);
    assert_eq!(new.state, LeadState::Alive);
    assert!(!h.world.borrow().alive(old.pid.unwrap()));
    assert_eq!(h.windows(), 1);
}

#[test]
fn a_live_session_holding_the_name_is_refused() {
    let h = H::new("");
    {
        let mut w = h.world.borrow_mut();
        let pid = w.spawn("claude --name lead-alpha");
        w.presences.push(Presence {
            pid,
            session_id: "someone-else".to_owned(),
            name: Some("lead-alpha".to_owned()),
            cwd: Some("/elsewhere".to_owned()),
            file: PathBuf::from("/fake/x.json"),
        });
    }
    let err = h.start("alpha").unwrap_err();
    assert!(err.contains("already named `lead-alpha`"), "{err}");
    assert_eq!(h.windows(), 0);
}

#[test]
fn folder_trust_is_never_answered() {
    let h = H::new("");
    h.world.borrow_mut().untrusted = true;
    assert!(h.start("alpha").unwrap_err().contains("not been trusted"));
    assert_eq!(h.windows(), 0);
    let mut w = h.world.borrow_mut();
    (w.untrusted, w.trust_dialog) = (false, true);
    drop(w);
    assert!(h.start("alpha").unwrap_err().contains("not been trusted"));
    assert_eq!(h.windows(), 0, "the window is closed");
    assert!(
        !h.typed().iter().any(|t| t == "<enter>"),
        "nothing typed into the dialog"
    );
    // Stopped, not dead: the watcher must not retry a folder only the
    // user can trust (the dry run saw it retry every 10 s).
    assert_eq!(h.record("alpha").state, LeadState::Stopped);
    let r = h.run(Actor::Watcher, |c| c.recover("alpha")).unwrap();
    assert!(matches!(r, crate::lead::Recovery::Skipped), "{r:?}");
    assert_eq!(h.windows(), 0);
}

#[test]
fn a_claude_that_never_comes_up_fails_and_closes_its_window() {
    let h = H::new("");
    h.world.borrow_mut().claude_fails = true;
    assert!(h.start("alpha").unwrap_err().contains("exited at once"));
    assert_eq!(h.windows(), 0);
}

#[test]
fn automatic_restarts_are_capped_per_day() {
    let h = H::new("\n[leads]\nmax_restarts_per_day = 2\n");
    h.start("alpha").unwrap();
    for _ in 0..2 {
        h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
        h.run(Actor::Manager, |c| c.lead("alpha", false)).unwrap();
    }
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    let err = h
        .run(Actor::Manager, |c| c.lead("alpha", false))
        .unwrap_err();
    assert!(err.contains("max_restarts_per_day = 2"), "{err}");
    // The user may always resume.
    assert!(h.lead("alpha", false).is_ok());
    // A day later the manager may again.
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.world.borrow_mut().clock += 86_400;
    assert!(h.run(Actor::Manager, |c| c.lead("alpha", false)).is_ok());
}
