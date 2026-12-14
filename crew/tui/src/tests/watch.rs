//! `beagle crew watch` rounds against the fakes and a real spool folder.

use beagle_utils::events::{append, Record, VERSION};

use super::lead::H;
use crate::lead::{Actor, Crew};
use crate::ports::ScoutProject;
use crate::state::LeadState;
use crate::watch::{Every, Hooks, NoHooks, Watcher};

fn event(tool: &str, kind: &str, project: &str, task: Option<&str>) -> Record {
    Record {
        v: VERSION,
        id: format!("{kind}-{project}-{}", task.unwrap_or("-")),
        time: "2026-12-11T15:30:00Z".to_owned(),
        tool: tool.to_owned(),
        kind: kind.to_owned(),
        project: project.to_owned(),
        project_title: project.to_owned(),
        task: task.map(str::to_owned),
        task_title: None,
        title: String::new(),
        subtitle: String::new(),
        body: String::new(),
        link: String::new(),
        rex: None,
    }
}

impl H {
    fn watcher<K: Hooks>(&self, hooks: K) -> Watcher<K> {
        Watcher::new(
            &self.state(),
            self.fx.path("events"),
            hooks,
            Every::default(),
        )
    }

    fn tick<K: Hooks>(&self, w: &mut Watcher<K>) -> Vec<String> {
        let now = self.world.borrow().clock;
        self.run(Actor::Watcher, |c| w.tick(c, now))
    }

    fn emit(&self, record: &Record) {
        append(&self.fx.path("events"), record).unwrap();
    }

    fn set_task(&self, project: &str, task: Option<&str>) {
        self.world.borrow_mut().projects.insert(
            project.to_owned(),
            ScoutProject {
                status: "active".to_owned(),
                current_task: task.map(str::to_owned),
            },
        );
    }

    fn label(&self, project: &str) -> String {
        let window = self.record(project).rex.window_id;
        self.world.borrow().windows[&window].label.clone()
    }
}

#[test]
fn the_window_label_follows_the_task_on_scout_events() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let mut w = h.watcher(NoHooks);
    h.tick(&mut w);
    assert_eq!(h.label("alpha"), "alpha · 03 add-retry");
    h.set_task("alpha", Some("04-ship-it"));
    h.world.borrow_mut().clock += 1; // well before the minute's poll
    let log = h.tick(&mut w);
    assert_eq!(h.label("alpha"), "alpha · 03 add-retry", "no event yet");
    assert_eq!(log, Vec::<String>::new());
    h.emit(&event("scout", "task_started", "alpha", Some("04-ship-it")));
    let log = h.tick(&mut w);
    assert_eq!(h.label("alpha"), "alpha · 04 ship-it");
    assert_eq!(h.record("alpha").window_label, "alpha · 04 ship-it");
    assert_eq!(log, vec!["alpha: window renamed to \"alpha · 04 ship-it\""]);
    // No task left: idle. Found by the minute's poll, without an event.
    h.set_task("alpha", None);
    h.world.borrow_mut().clock += 60;
    h.tick(&mut w);
    assert_eq!(h.label("alpha"), "alpha · idle");
}

#[test]
fn the_window_label_follows_a_silent_status_change_within_a_round() {
    // `waiting` writes no scout event, only a log line: the watcher sees
    // the project's log.md change and renames without the minute's poll.
    let h = H::new("");
    let dir = h.fx.path("store/alpha");
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("log.md");
    std::fs::write(&log, "# log\n").unwrap();
    h.world.borrow_mut().rows = vec![crate::ports::ScoutRow {
        id: "alpha".to_owned(),
        status: "active".to_owned(),
        dir: dir.clone(),
        ..Default::default()
    }];
    h.start("alpha").unwrap();
    let mut w = h.watcher(NoHooks);
    h.tick(&mut w);
    assert_eq!(h.label("alpha"), "alpha · 03 add-retry");
    // A log line that changes nothing renames nothing.
    std::fs::write(&log, "# log\n- a note\n").unwrap();
    h.world.borrow_mut().clock += 1;
    assert_eq!(h.tick(&mut w), Vec::<String>::new());
    // 03 goes to waiting, the lead blocks 04: scout now says 04.
    h.set_task("alpha", Some("04-ask-approval"));
    std::fs::write(
        &log,
        "# log\n- a note\n- `03-add-retry` working → waiting\n",
    )
    .unwrap();
    h.world.borrow_mut().clock += 1;
    let lines = h.tick(&mut w);
    assert_eq!(h.label("alpha"), "alpha · 04 ask-approval");
    assert_eq!(
        lines,
        vec!["alpha: window renamed to \"alpha · 04 ask-approval\""]
    );
}

#[test]
fn a_project_done_event_retires_the_lead() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let mut w = h.watcher(NoHooks);
    h.tick(&mut w);
    h.close("alpha", "done");
    h.world.borrow_mut().clock += 1;
    h.emit(&event("scout", "project_done", "alpha", None));
    let log = h.tick(&mut w);
    assert!(log.iter().any(|l| l.contains("lead retired")), "{log:?}");
    assert_eq!(h.windows(), 0);
    assert_eq!(h.retired("alpha").len(), 1);
}

#[test]
fn a_crashed_lead_is_resumed_within_seconds() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let mut w = h.watcher(NoHooks);
    h.tick(&mut w);
    h.world.borrow_mut().kill9(h.record("alpha").pid.unwrap());
    h.world.borrow_mut().clock += 10;
    let log = h.tick(&mut w);
    assert!(log.iter().any(|l| l.contains("lead resumed")), "{log:?}");
    let rec = h.record("alpha");
    assert_eq!(rec.state, LeadState::Alive);
    assert_eq!(rec.restarts[0].by, "watcher");
    assert_eq!(rec.restarts[0].exit_code, Some(137));
}

#[test]
fn stop_makes_the_watcher_do_nothing_but_log() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let stop = h.fx.path("state/STOP");
    std::fs::write(&stop, "").unwrap();
    let mut w = h.watcher(NoHooks);
    h.close("alpha", "done");
    h.emit(&event("scout", "project_done", "alpha", None));
    let log = h.tick(&mut w);
    assert_eq!(log, vec!["STOP is set: doing nothing until it is removed"]);
    h.world.borrow_mut().clock += 600;
    assert_eq!(h.tick(&mut w), Vec::<String>::new(), "logged once");
    assert_eq!(h.record("alpha").state, LeadState::Alive);
    assert_eq!(h.windows(), 1);
    std::fs::remove_file(&stop).unwrap();
    let log = h.tick(&mut w);
    assert_eq!(log[0], "STOP removed: watching again");
    assert_eq!(h.retired("alpha").len(), 1, "{log:?}");
}

/// Records what the hook point receives.
#[derive(Default)]
struct Spy {
    events: Vec<String>,
    sweeps: usize,
}

impl Hooks for Spy {
    fn tools(&self) -> Vec<String> {
        vec!["sandbox".to_owned()]
    }
    fn on_event(&mut self, _crew: &Crew<'_>, event: &Record) -> Vec<String> {
        self.events.push(event.id.clone());
        Vec::new()
    }
    fn on_sweep(&mut self, _crew: &Crew<'_>) -> Vec<String> {
        self.sweeps += 1;
        Vec::new()
    }
}

#[test]
fn the_spool_cursor_survives_a_restart_and_hooks_see_their_spools() {
    let h = H::new("");
    let mut w = h.watcher(Spy::default());
    h.tick(&mut w); // no spool yet: it is read from its start once it appears
    h.emit(&event("sandbox", "stopped", "alpha-03-3f9a", None));
    h.world.borrow_mut().clock += 1;
    h.tick(&mut w);
    assert_eq!(w.hooks().events, vec!["stopped-alpha-03-3f9a--"]);
    assert_eq!(w.hooks().sweeps, 1);
    drop(w);
    // A new watcher (launchd restarted it) carries on after the last event.
    let mut w = h.watcher(Spy::default());
    h.emit(&event("sandbox", "done", "alpha-03-3f9a", None));
    h.tick(&mut w);
    assert_eq!(w.hooks().events, vec!["done-alpha-03-3f9a--"]);
    // A rotated spool: the rest of the old file, then the new one.
    let spool = h.fx.path("events/sandbox.jsonl");
    h.emit(&event("sandbox", "a", "x", None));
    std::fs::rename(&spool, h.fx.path("events/sandbox.jsonl.1")).unwrap();
    h.emit(&event("sandbox", "b", "x", None));
    h.tick(&mut w);
    assert_eq!(
        w.hooks().events,
        vec!["done-alpha-03-3f9a--", "a-x--", "b-x--"]
    );
    // A missing spool folder is not an error.
    std::fs::remove_dir_all(h.fx.path("events")).unwrap();
    assert_eq!(h.tick(&mut w), Vec::<String>::new());
}

#[test]
fn parses_sweep_and_watch() {
    use crate::cli::{parse, Command};
    let p = |args: &[&str]| parse(args.iter().map(std::ffi::OsString::from).collect());
    assert_eq!(
        p(&["sweep", "--dry-run", "--json", "--config=c.toml"]),
        Ok(Command::Sweep {
            dry_run: true,
            json: true,
            config: Some("c.toml".into()),
        })
    );
    assert_eq!(
        p(&["sweep"]),
        Ok(Command::Sweep {
            dry_run: false,
            json: false,
            config: None,
        })
    );
    assert_eq!(p(&["watch"]), Ok(Command::Watch { config: None }));
    assert_eq!(
        p(&["watch", "install", "--config", "c.toml"]),
        Ok(Command::WatchInstall {
            config: Some("c.toml".into()),
        })
    );
    assert_eq!(p(&["watch", "uninstall"]), Ok(Command::WatchUninstall));
    assert_eq!(p(&["watch", "status"]), Ok(Command::WatchStatus));
    for bad in [
        &["sweep", "--now"][..],
        &["sweep", "alpha"],
        &["watch", "restart"],
        &["watch", "uninstall", "--config", "x"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_plist_runs_the_watcher_kept_alive_with_its_logs_in_state() {
    use crate::watch::service::{parse_print, render_plist, Plist, LABEL};
    let text = render_plist(&Plist {
        program: "/opt/homebrew/bin/beagle".into(),
        args: vec![
            "crew".into(),
            "watch".into(),
            "--config".into(),
            "/tmp/a&b.toml".into(),
        ],
        log_dir: "/home/me/.local/state/beagle/crew/logs".into(),
        working_dir: "/home/me".into(),
        env: vec![("BEAGLE_CREW_ROLE".into(), "watcher".into())],
    });
    assert_eq!(LABEL, "com.beagle.crew.watch");
    for want in [
        "<string>com.beagle.crew.watch</string>",
        "<string>/opt/homebrew/bin/beagle</string>\n        <string>crew</string>\n        \
         <string>watch</string>",
        "<string>/tmp/a&amp;b.toml</string>",
        "<key>KeepAlive</key>\n    <true/>",
        "<key>BEAGLE_CREW_ROLE</key>\n        <string>watcher</string>",
        "crew/logs/watch.out.log</string>",
        "crew/logs/watch.err.log</string>",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    assert_eq!(
        parse_print("\tstate = running\n\tpid = 4242\n"),
        (Some("running".to_owned()), Some(4242))
    );
    assert_eq!(
        parse_print("state = waiting\n"),
        (Some("waiting".to_owned()), None)
    );
}

#[test]
fn the_watcher_audits_an_invalid_crew_toml_once_per_change() {
    use crate::watch::run::Reloader;
    let h = H::new("");
    let path = h.fx.path("crew.toml");
    let state = h.state();
    let mut r = Reloader::default();
    let mut lines = Vec::new();
    let mut log = |l: &str| lines.push(l.to_owned());
    let invalid = || {
        crate::audit::read(&state)
            .into_iter()
            .filter(|l| l.action == "config.invalid")
            .collect::<Vec<_>>()
    };
    r.refresh(&path, &state, 0, &mut log);
    assert!(r.current.is_some());
    std::fs::write(&path, "[roles.lead]\nmodel = 3\n").unwrap();
    for now in [60, 120, 125, 180] {
        r.refresh(&path, &state, now, &mut log);
    }
    assert!(r.current.is_none());
    let found = invalid();
    assert_eq!(found.len(), 1, "once, not every reload");
    assert_eq!(found[0].actor.kind, "watcher");
    assert_eq!(found[0].result, "refused");
    assert_eq!(found[0].config.as_deref(), Some(path.to_str().unwrap()));
    // Different problems: audited again. Fixed, then broken the same way:
    // a change too.
    std::fs::write(&path, "nonsense = [\n").unwrap();
    r.refresh(&path, &state, 240, &mut log);
    assert_eq!(invalid().len(), 2);
    std::fs::write(&path, h.fx.toml()).unwrap();
    r.refresh(&path, &state, 300, &mut log);
    assert!(r.current.is_some());
    std::fs::write(&path, "nonsense = [\n").unwrap();
    r.refresh(&path, &state, 360, &mut log);
    r.refresh(&path, &state, 420, &mut log);
    assert_eq!(invalid().len(), 3);
    drop(log);
    assert!(lines
        .iter()
        .any(|l| l == "crew.toml is valid again: acting again"));
}
