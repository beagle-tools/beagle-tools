//! The TUI's view (`Crew::view`) on the status fixture: each open
//! project's tasks, log and workers, the STOP latch, the watcher, the audit
//! tail; and the background refresher.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::lead::H;
use super::status::{fixture, task_file, T0};
use crate::lead::Actor;
use crate::ports::SandboxRun;
use crate::tui::data::LOG_LINES;
use crate::tui::{CrewView, Refresher};
use crate::worker::{self, Worker};

pub(super) fn view(h: &H) -> CrewView {
    #[allow(clippy::redundant_closure_for_method_calls)]
    // a method path is not general over Crew's lifetime
    let v = h.run(Actor::User, |c| c.view());
    v.unwrap()
}

fn set_status(h: &H, project: &str, id: &str, status: &str) {
    let path = h.fx.path(&format!("store/{project}/tasks/{id}.md"));
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replace("status = \"todo\"", &format!("status = \"{status}\"")),
    )
    .unwrap();
}

#[test]
fn every_open_project_has_its_lead_tasks_and_log() {
    let h = fixture();
    set_status(&h, "alpha", "03-add-retry", "working");
    set_status(&h, "alpha", "04-pick-runtime", "blocked");
    task_file(&h.fx.path("store/alpha"), "01-plan", "Plan it");
    let v = view(&h);
    assert_eq!(v.at, T0);
    assert_eq!(v.status.projects.len(), 5);
    let slugs: Vec<&str> = v.leads.keys().map(String::as_str).collect();
    assert_eq!(slugs, ["alpha", "beta", "epsilon", "gamma", "zeta"]);

    let alpha = &v.leads["alpha"];
    let rec = alpha.record.as_ref().unwrap();
    assert_eq!(
        (rec.model.as_str(), rec.effort.as_deref()),
        ("opus", Some("high"))
    );
    assert!(!rec.rex.window_id.is_empty(), "t needs the window id");
    let tasks: Vec<(&str, &str, Option<&str>)> = alpha
        .tasks
        .iter()
        .map(|t| (t.id.as_str(), t.status.as_str(), t.question.as_deref()))
        .collect();
    assert_eq!(
        tasks,
        [
            ("01-plan", "todo", None),
            ("03-add-retry", "working", None),
            (
                "04-pick-runtime",
                "blocked",
                Some("Which container runtime: podman or docker?")
            ),
        ]
    );
    assert_eq!(
        alpha.tasks[1].title.as_deref(),
        Some("Add retry to the fetcher")
    );
    let log: Vec<&str> = alpha.log.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(log.last(), Some(&"tests pass, opening the PR"));
    assert_eq!(log.len(), 3);
    assert_eq!(alpha.log[2].age_secs, 10 * 60);

    let gamma = &v.leads["gamma"];
    assert!(gamma.record.is_none() && gamma.tasks.is_empty() && gamma.log.is_empty());
    assert!(v.manager.is_none());
}

#[test]
fn the_log_keeps_only_the_newest_lines() {
    let h = fixture();
    let mut log = String::new();
    for i in 0..LOG_LINES + 50 {
        writeln!(log, "- **2026-12-11 14:00 UTC** line {i}").unwrap();
    }
    std::fs::write(h.fx.path("store/gamma/log.md"), log).unwrap();
    let v = view(&h);
    let gamma = &v.leads["gamma"].log;
    assert_eq!(gamma.len(), LOG_LINES);
    assert_eq!(gamma[0].text, "line 50");
    assert_eq!(
        gamma[LOG_LINES - 1].text,
        format!("line {}", LOG_LINES + 49)
    );
}

#[test]
fn stop_and_the_watcher_heartbeat() {
    let h = fixture();
    let v = view(&h);
    assert_eq!(v.stop, None);
    assert!(!v.watcher.healthy() && v.watcher.pid.is_none());

    let state = h.state();
    state.set_stop(T0 - 60, "user").unwrap();
    let live = h.record("alpha").pid.unwrap();
    state.write_heartbeat(live, T0 - 10, T0 - 3600).unwrap();
    let v = view(&h);
    assert!(
        v.stop.as_deref().unwrap().contains("by user"),
        "{:?}",
        v.stop
    );
    assert_eq!(v.watcher.pid, Some(live));
    assert_eq!(v.watcher.age_secs, Some(10));
    assert!(v.watcher.healthy());

    // A heartbeat older than two intervals is stale.
    state.write_heartbeat(live, T0 - 500, T0 - 3600).unwrap();
    assert!(!view(&h).watcher.healthy());
    // So is a fresh one from a pid that's gone.
    state.write_heartbeat(4_000_000, T0 - 5, T0 - 3600).unwrap();
    let w = view(&h).watcher;
    assert!(!w.running && !w.healthy());
}

#[test]
fn a_leads_workers_come_with_their_runs_state() {
    let h = fixture();
    let mut rec = h.record("alpha");
    let worker = |id: &str, dir: &str| Worker {
        sandbox_id: id.to_owned(),
        task: "03-add-retry".to_owned(),
        run_dir: dir.to_owned(),
        status: worker::RUNNING.to_owned(),
        ..Worker::default()
    };
    worker::set_workers(
        &mut rec,
        &[
            worker("fix-3f9a", "/runs/fix-3f9a"),
            worker("gone-0000", "/runs/gone"),
        ],
    );
    h.state().write_lead(&rec).unwrap();
    h.world.borrow_mut().sandbox_states.insert(
        PathBuf::from("/runs/fix-3f9a"),
        SandboxRun {
            status: "running".to_owned(),
            attempt: 2,
            prs: vec!["https://github.com/acme/widgets/pull/12".to_owned()],
            ..SandboxRun::default()
        },
    );
    let v = view(&h);
    let workers = &v.leads["alpha"].workers;
    assert_eq!(workers.len(), 2);
    assert_eq!(workers[0].worker.sandbox_id, "fix-3f9a");
    let run = workers[0].run.as_ref().unwrap();
    assert_eq!((run.attempt, run.prs.len()), (2, 1));
    assert!(
        workers[1].run.is_none(),
        "an unreadable run is still listed"
    );
    assert_eq!(v.leads["beta"].workers.len(), 0);
}

#[test]
fn the_audit_tail_is_newest_first() {
    let h = fixture();
    let v = view(&h);
    assert_ne!(v.audit.len(), 0);
    let times: Vec<i64> = v
        .audit
        .iter()
        .filter_map(crate::audit::Line::unix)
        .collect();
    assert!(times.windows(2).all(|w| w[0] >= w[1]), "{times:?}");
    assert!(v
        .audit
        .iter()
        .any(|l| l.action == "lead.start" && l.project == "alpha"));
}

/// Polls `r` until it yields a build, for at most 5 s.
fn next<T: Send + 'static>(r: &Refresher<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(t) = r.latest() {
            return t;
        }
        assert!(Instant::now() < deadline, "no build within 5 s");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_refresher_builds_at_once_then_when_poked() {
    let builds = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&builds);
    let r = Refresher::spawn(Duration::from_secs(3600), move || {
        counter.fetch_add(1, Ordering::SeqCst) + 1
    });
    assert_eq!(next(&r), 1);
    assert_eq!(r.latest(), None, "nothing new until the interval or a poke");
    r.poke();
    assert_eq!(next(&r), 2);
}

#[test]
fn the_refresher_rebuilds_every_interval_and_latest_skips_old_builds() {
    let r = Refresher::spawn(Duration::from_millis(10), {
        let mut n = 0;
        move || {
            n += 1;
            n
        }
    });
    std::thread::sleep(Duration::from_millis(100));
    let first = next(&r);
    assert!(first > 1, "several builds in 100 ms: {first}");
    let later = next(&r);
    assert!(later > first);
}
