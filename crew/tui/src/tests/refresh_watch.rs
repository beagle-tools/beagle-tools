//! The watcher's refresh after an upgrade (task 26): what it queues, the
//! order it goes in, and when it waits, against the fakes. The command it
//! spawns is run by hand here ([`H::finish_refresh`]).

use super::lead::H;
use crate::lead::{Actor, Report};
use crate::watch::refresh::{self, Item, Queue, Status};
use crate::watch::refresh_step::{self, LEAD_LIMIT};
use crate::watch::run::tell_upgrade;
use crate::watch::{Every, NoHooks, Watcher};

impl H {
    /// Starts `leads` and the manager.
    pub(super) fn up(&self, leads: &[&str]) {
        for p in leads {
            self.start(p).unwrap();
        }
        self.run(Actor::User, |c| c.manager(false)).unwrap();
    }

    /// Marks a session idle for two minutes (its presence file says so).
    pub(super) fn make_idle(&self, project: Option<&str>) {
        let id = match project {
            Some(p) => self.record(p).session_id,
            None => self.state().read_manager().unwrap().unwrap().session_id,
        };
        let mut w = self.world.borrow_mut();
        let since = w.clock - 120;
        for p in w.presences.iter_mut().filter(|p| p.session_id == id) {
            p.idle_since = Some(since);
        }
    }

    /// An upgrade from `0.0.1-old` to this crew, as the watcher notes it.
    pub(super) fn upgrade_now(&self) -> Vec<String> {
        std::fs::write(self.state().root().join("upgraded-from"), "0.0.1-old").unwrap();
        self.run(Actor::Watcher, tell_upgrade)
    }

    pub(super) fn refresh_step(&self) -> Vec<String> {
        let now = self.world.borrow().clock;
        self.run(Actor::Watcher, |c| refresh_step::step(c, now))
    }

    pub(super) fn queue_now(&self) -> Queue {
        let _lock = refresh::lock(&self.state()).unwrap();
        refresh::read(&self.state()).unwrap().unwrap()
    }

    pub(super) fn item_of(&self, project: &str) -> Item {
        let q = self.queue_now();
        q.items.into_iter().find(|i| i.project == project).unwrap()
    }

    /// Every `beagle crew refresh` the watcher spawned: its target.
    pub(super) fn spawned(&self) -> Vec<String> {
        self.world
            .borrow()
            .detached
            .iter()
            .map(|(argv, _)| argv[1..].join(" "))
            .collect()
    }

    /// Runs the spawned `beagle crew refresh` for `project` (`None`: the
    /// manager) as the watcher, then ends its process.
    pub(super) fn finish_refresh(&self, project: Option<&str>) -> Result<Report, String> {
        let pid = self.item_of(project.unwrap_or("")).pid;
        let done = self.run(Actor::Watcher, |c| c.refresh_cmd(project));
        if let Some(pid) = pid {
            self.world.borrow_mut().exit(pid);
        }
        done
    }

    fn audit_text(&self) -> String {
        std::fs::read_to_string(self.fx.path("state/audit.jsonl")).unwrap()
    }
}

#[test]
fn an_upgrade_queues_the_live_leads_then_the_manager() {
    let h = H::new("");
    h.up(&["alpha", "beta"]);
    h.run(Actor::User, |c| c.stop("beta", true)).unwrap();
    let log = h.upgrade_now();
    assert!(
        log.iter()
            .any(|l| l.contains("queued 1 lead(s) and the manager")),
        "{log:?}"
    );
    let q = h.queue_now();
    let order: Vec<&str> = q.items.iter().map(|i| i.project.as_str()).collect();
    assert_eq!(order, ["alpha", ""], "the stopped beta isn't queued");
    assert_eq!(q.from, "0.0.1-old");
    assert!(q.items.iter().all(|i| i.status == Status::Queued));
    assert!(h.audit_text().contains("\"refresh.queued\""));
    assert!(h
        .typed()
        .iter()
        .any(|t| t.contains("Crew is moving every lead")));
    // The same upgrade again changes nothing.
    std::fs::write(h.state().root().join("upgraded-from"), "0.0.1-old").unwrap();
    h.run(Actor::Watcher, tell_upgrade);
    assert_eq!(h.queue_now(), q);
}

#[test]
fn a_lead_whose_project_is_finished_is_not_queued() {
    let h = H::new("");
    h.up(&["alpha", "beta"]);
    super::refresh::all_tasks_closed(&h, "alpha");
    let log = h.upgrade_now();
    assert!(
        log.iter()
            .any(|l| l.contains("alpha's project has no open tasks")),
        "{log:?}"
    );
    let q = h.queue_now();
    let order: Vec<&str> = q.items.iter().map(|i| i.project.as_str()).collect();
    assert_eq!(order, ["beta", ""]);
}

#[test]
fn an_idle_lead_is_refreshed_while_a_busy_one_stays_queued() {
    let h = H::new("");
    h.up(&["alpha", "beta"]);
    h.upgrade_now();
    h.make_idle(Some("beta"));
    let log = h.refresh_step();
    assert!(
        log.iter().any(|l| l.contains("beta's lead is idle")),
        "{log:?}"
    );
    assert_eq!(h.spawned(), ["crew refresh beta"]);
    let (argv, env) = h.world.borrow().detached[0].clone();
    assert_eq!(
        argv[0], "beagle",
        "crew's own beagle (none pinned in tests)"
    );
    assert!(env.contains(&("BEAGLE_CREW_ROLE".to_owned(), "watcher".to_owned())));
    assert!(env
        .iter()
        .any(|(k, v)| k == "BEAGLE_CREW_STATE" && std::path::Path::new(v) == h.state().root()));
    assert_eq!(h.item_of("beta").status, Status::Running);
    assert_eq!(h.item_of("alpha").status, Status::Queued);
    // One at a time: nothing else while beta's refresh runs.
    h.make_idle(Some("alpha"));
    h.refresh_step();
    assert_eq!(h.spawned().len(), 1);
    let old = h.record("beta").session_id;
    h.finish_refresh(Some("beta")).unwrap();
    assert_ne!(h.record("beta").session_id, old);
    assert_eq!(h.item_of("beta").status, Status::Done);
    h.refresh_step();
    assert_eq!(h.spawned(), ["crew refresh beta", "crew refresh alpha"]);
}

#[test]
fn the_manager_goes_after_the_leads_and_only_with_an_empty_input_box() {
    let h = H::new("");
    h.up(&["alpha"]);
    h.upgrade_now();
    h.make_idle(None);
    h.refresh_step();
    assert!(
        h.spawned().is_empty(),
        "alpha is busy, so the manager waits"
    );
    h.make_idle(Some("alpha"));
    h.refresh_step();
    h.finish_refresh(Some("alpha")).unwrap();
    // Every lead done: the summary first.
    h.refresh_step();
    let summary = h
        .typed()
        .into_iter()
        .find(|t| t.contains("refresh done"))
        .unwrap();
    assert!(summary.contains("refreshed 1 lead (alpha)"), "{summary}");
    assert!(summary.contains("Crew restarts you next"), "{summary}");
    assert_eq!(h.spawned(), ["crew refresh alpha"]);
    // The user is typing in the manager: it waits.
    h.world.borrow_mut().input = Some("half a thought".to_owned());
    h.refresh_step();
    assert_eq!(h.spawned().len(), 1);
    h.world.borrow_mut().input = None;
    h.refresh_step();
    assert_eq!(
        h.spawned(),
        ["crew refresh alpha", "crew refresh --manager"]
    );
    let old = h.state().read_manager().unwrap().unwrap().session_id;
    h.finish_refresh(None).unwrap();
    let new = h.state().read_manager().unwrap().unwrap();
    assert_ne!(new.session_id, old);
    assert!(new.previous_sessions.contains(&old));
    let brief = h
        .typed()
        .into_iter()
        .find(|t| t.contains("started fresh"))
        .unwrap();
    assert!(brief.contains("crew refreshed 1 lead (alpha)"), "{brief}");
    let log = h.refresh_step();
    assert!(
        log.iter().any(|l| l.contains("refresh: finished")),
        "{log:?}"
    );
    assert!(h.queue_now().finished);
}

#[test]
fn a_lead_busy_for_an_hour_is_dropped_and_the_manager_told() {
    let h = H::new("");
    h.up(&["alpha"]);
    h.upgrade_now();
    h.world.borrow_mut().clock += LEAD_LIMIT;
    h.refresh_step();
    let item = h.item_of("alpha");
    assert_eq!(item.status, Status::Failed);
    assert!(item.why.unwrap().contains("busy for 60 min"));
    let line = h
        .typed()
        .into_iter()
        .find(|t| t.contains("[crew] refresh:"))
        .unwrap();
    assert!(line.contains("alpha's lead wasn't refreshed"), "{line}");
    assert_eq!(h.spawned(), Vec::<String>::new());
    assert!(h.audit_text().contains("\"refresh.lead\""));
}

#[test]
fn nothing_is_refreshed_under_stop() {
    let h = H::new("");
    h.up(&["alpha"]);
    h.upgrade_now();
    h.state().set_stop(0, "user").unwrap();
    h.make_idle(Some("alpha"));
    h.make_idle(None);
    for _ in 0..3 {
        assert_eq!(h.refresh_step(), Vec::<String>::new());
    }
    assert_eq!(h.spawned(), Vec::<String>::new());
    let busy = h
        .run(Actor::Watcher, |c| c.refresh_cmd(Some("alpha")))
        .unwrap();
    assert!(busy[0].contains("STOP"), "{busy:?}");
    assert_eq!(h.item_of("alpha").status, Status::Queued);
}

#[test]
fn the_queue_survives_a_watcher_restart() {
    let h = H::new("");
    h.up(&["alpha", "beta"]);
    h.upgrade_now();
    h.make_idle(Some("alpha"));
    h.refresh_step();
    // The watcher restarts on the same version: the queue is as it was.
    let before = h.queue_now();
    std::fs::write(
        h.state().root().join("watch-version"),
        env!("CARGO_PKG_VERSION"),
    )
    .unwrap();
    crate::watch::run::tell_if_upgraded(&h.state(), &mut |_| {});
    h.run(Actor::Watcher, tell_upgrade);
    assert_eq!(h.queue_now(), before);
    // A new watcher picks up where the old one was.
    let mut w = Watcher::new(&h.state(), h.fx.path("events"), NoHooks, Every::default());
    h.finish_refresh(Some("alpha")).unwrap();
    h.make_idle(Some("beta"));
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| w.tick(c, now));
    assert_eq!(h.spawned(), ["crew refresh alpha", "crew refresh beta"]);
    // A refresh that dies without a result fails, and the manager hears.
    let pid = h.item_of("beta").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    h.refresh_step();
    let beta = h.item_of("beta");
    assert_eq!(beta.status, Status::Failed);
    assert!(beta.why.unwrap().contains("without a result"));
}

#[test]
fn a_second_upgrade_requeues_only_what_the_newer_crew_has_not_refreshed() {
    let h = H::new("");
    h.up(&["alpha", "beta"]);
    let now = env!("CARGO_PKG_VERSION");
    h.run(Actor::Watcher, |c| {
        refresh::queue(c, "0.0.1-old", "0.0.2-mid")
    });
    h.make_idle(Some("alpha"));
    h.refresh_step();
    h.finish_refresh(Some("alpha")).unwrap();
    assert_eq!(h.item_of("alpha").version.as_deref(), Some(now));
    h.run(Actor::Watcher, |c| refresh::queue(c, "0.0.2-mid", now));
    let q = h.queue_now();
    assert_eq!(q.version, now);
    let status: Vec<(&str, Status)> = q
        .items
        .iter()
        .map(|i| (i.project.as_str(), i.status))
        .collect();
    assert_eq!(
        status,
        [
            ("alpha", Status::Done),
            ("beta", Status::Queued),
            ("", Status::Queued)
        ]
    );
    // Asked again anyway, alpha isn't refreshed twice.
    h.make_idle(Some("alpha"));
    let again = h
        .run(Actor::Watcher, |c| c.refresh_cmd(Some("alpha")))
        .unwrap();
    assert!(again[0].contains("already refreshed"), "{again:?}");
}
