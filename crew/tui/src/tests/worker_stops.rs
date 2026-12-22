//! The watcher's stop table for sandboxed workers: each reason, the
//! auto-resume caps, duplicates, and reading the real sandbox's output.

use std::path::PathBuf;

use super::workers::{actions, crew_lines, lead_h, poll, run, worker};
use crate::config::SandboxWorkers;
use crate::lead::Actor;
use crate::worker::{decide, Action, Worker};

#[test]
fn done_tells_the_lead_once_with_the_prs() {
    let h = lead_h("");
    run(&h).unwrap();
    {
        let mut w = h.world.borrow_mut();
        w.sandbox_stops("run-1", "done", "all tests pass\u{1b}[31m");
        let run = w
            .sandbox_states
            .get_mut(&PathBuf::from("/runs/run-1"))
            .unwrap();
        run.prs = vec!["https://github.com/acme/widgets/pull/7".to_owned()];
    }
    poll(&h);
    poll(&h);
    let lines = crew_lines(&h);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("[crew] Worker sbx-run-1 done: all tests pass. PRs: https://github.com/acme/widgets/pull/7."),
        "{lines:?}"
    );
    assert!(!lines[0].contains('\u{1b}'));
    assert_eq!(worker(&h).status, "done");
    assert_eq!(actions(&h), ["worker.run ok", "worker.stop_seen ok"]);
}

#[test]
fn blocked_auth_and_critical_command_go_to_the_user_never_resumed() {
    for reason in ["blocked_auth", "critical_command"] {
        let h = lead_h("\n[workers.sandbox]\nauto_resume = [\"killed\", \"no_progress\"]\n");
        run(&h).unwrap();
        h.world
            .borrow_mut()
            .sandbox_stops("run-1", reason, "GitHub said 401");
        poll(&h);
        let w = h.world.borrow();
        assert_eq!(w.sandbox_resumes.len(), 0);
        let (project, task, q) = &w.blocked[0];
        assert_eq!((project.as_str(), task.as_str()), ("alpha", "03-add-retry"));
        assert!(
            q.starts_with(&format!("Sandbox worker sbx-run-1 stopped: {reason}")),
            "{q}"
        );
        drop(w);
        assert!(crew_lines(&h)[0].contains("Crew blocked task 03-add-retry"));
        assert_eq!(
            actions(&h),
            [
                "worker.run ok",
                "worker.stop_seen ok",
                "worker.escalated ok"
            ]
        );
        // Nor may the lead resume it.
        let e = h
            .run(Actor::Lead, |c| c.worker_resume("run-1", None))
            .unwrap_err();
        assert!(e.contains("only the user resumes it"), "{e}");
    }
}

#[test]
fn listed_reasons_auto_resume_under_the_cap_then_escalate() {
    let h = lead_h("\n[workers.sandbox]\nauto_resume = [\"killed\"]\nmax_auto_resumes = 1\n");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "killed", "container died");
    poll(&h);
    assert_eq!(
        h.world.borrow().sandbox_resumes,
        [("run-1".to_owned(), None)]
    );
    assert!(crew_lines(&h)[0].contains("Crew resumed it (1 of 1 resumes for task 03)"));
    assert_eq!(worker(&h).status, "running");
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "killed", "container died");
    poll(&h);
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 1);
    assert_eq!(h.world.borrow().blocked.len(), 1);
    assert!(
        crew_lines(&h)[1].contains("crew's cap is reached"),
        "{:?}",
        crew_lines(&h)
    );
    assert_eq!(
        actions(&h),
        [
            "worker.run ok",
            "worker.stop_seen ok",
            "worker.resume ok",
            "worker.stop_seen ok",
            "worker.escalated ok",
        ]
    );
}

#[test]
fn a_kill_by_stop_all_is_recorded_only() {
    let h = lead_h("\n[workers.sandbox]\nauto_resume = [\"killed\"]\n");
    run(&h).unwrap();
    h.run(Actor::User, |c| c.stop_all()).unwrap();
    assert_eq!(h.world.borrow().sandboxes_stopped, ["run-1"]);
    assert_eq!(worker(&h).stop_requested.as_deref(), Some("stop --all"));
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "killed", "stopped");
    h.run(Actor::User, |c| c.unstop()).unwrap();
    poll(&h);
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 0);
    assert_eq!(crew_lines(&h).len(), 0);
    assert_eq!(worker(&h).status, "killed");
}

#[test]
fn a_second_no_progress_on_the_task_is_blocked() {
    let h = lead_h("\n[workers.sandbox]\nauto_resume = [\"no_progress\"]\nmax_auto_resumes = 5\n");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "no_progress", "stuck");
    poll(&h);
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 1);
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "no_progress", "stuck");
    poll(&h);
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 1);
    assert!(h.world.borrow().blocked[0]
        .2
        .contains("a second no_progress"));
}

#[test]
fn a_spool_event_is_handled_once_and_unknown_runs_are_ignored() {
    let h = lead_h("");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "timeout", "4h used");
    let event = |id: &str| beagle_utils::events::Record {
        v: 1,
        id: "e1".to_owned(),
        time: String::new(),
        tool: "sandbox".to_owned(),
        kind: "failed".to_owned(),
        project: id.to_owned(),
        project_title: String::new(),
        task: Some("attempt-1".to_owned()),
        task_title: None,
        title: String::new(),
        subtitle: String::new(),
        body: String::new(),
        link: String::new(),
        rex: None,
    };
    assert_eq!(
        h.run(Actor::Watcher, |c| c.worker_event(&event("other-1a2b")))
            .len(),
        0
    );
    assert_eq!(
        h.run(Actor::Watcher, |c| c.worker_event(&event("--evil")))
            .len(),
        0
    );
    let log = h.run(Actor::Watcher, |c| c.worker_event(&event("run-1")));
    assert_eq!(
        log[0],
        "alpha: worker sbx-run-1 stopped: timeout (attempt 1)"
    );
    // The same event again, and the poll: nothing more.
    h.run(Actor::Watcher, |c| c.worker_event(&event("run-1")));
    poll(&h);
    assert_eq!(crew_lines(&h).len(), 1);
    assert!(crew_lines(&h)[0].contains("Checkpoint: /runs/run-1/checkpoint.md"));
    assert_eq!(actions(&h), ["worker.run ok", "worker.stop_seen ok"]);
}

#[test]
fn a_run_still_tearing_down_waits_and_a_dead_runner_is_crashed() {
    let h = lead_h("");
    run(&h).unwrap();
    let runner = h.world.borrow_mut().spawn("beagle sandbox runner run-1");
    {
        let mut w = h.world.borrow_mut();
        let run = w
            .sandbox_states
            .get_mut(&PathBuf::from("/runs/run-1"))
            .unwrap();
        run.status = "stopping".to_owned();
        run.stop_reason = Some("done".to_owned());
        run.pid = runner;
    }
    assert_eq!(poll(&h).len(), 0);
    assert_eq!(worker(&h).status, "running");
    h.world.borrow_mut().kill9(runner);
    let log = poll(&h);
    assert_eq!(
        log[0],
        "alpha: worker sbx-run-1 stopped: crashed (attempt 1)"
    );
    assert_eq!(worker(&h).status, "crashed");
}

#[test]
fn the_table_in_code() {
    let cfg = |auto: &[&str]| SandboxWorkers {
        auto_resume: auto.iter().map(|s| (*s).to_owned()).collect(),
        max_auto_resumes: 2,
        max_extra_spend: 0.0,
    };
    let w = Worker {
        sandbox_id: "a".to_owned(),
        task: "03".to_owned(),
        ..Worker::default()
    };
    let all = [w.clone()];
    let none = cfg(&[]);
    assert_eq!(decide("done", &w, &all, &none), Action::Done);
    for r in [
        "agent_blocked",
        "budget",
        "timeout",
        "no_progress",
        "killed",
        "failed",
        "crashed",
    ] {
        assert_eq!(decide(r, &w, &all, &none), Action::Lead, "{r}");
    }
    let every = cfg(&["killed", "no_progress"]);
    for r in ["blocked_auth", "critical_command"] {
        assert!(
            matches!(decide(r, &w, &all, &every), Action::Escalate { .. }),
            "{r}"
        );
    }
    assert_eq!(decide("killed", &w, &all, &every), Action::AutoResume);
    let stopped = Worker {
        stop_requested: Some("stop --all".to_owned()),
        ..w.clone()
    };
    assert_eq!(decide("killed", &stopped, &all, &every), Action::Record);
    let used = [Worker {
        resumes: 1,
        auto_resumes: 1,
        task: "03-x".to_owned(),
        ..w.clone()
    }];
    assert!(matches!(
        decide("killed", &w, &used, &every),
        Action::Escalate { .. }
    ));
}

#[test]
fn the_real_sandbox_output_and_state_are_read_strictly() {
    use crate::system::{run_from_state_json, started_from_output};
    let out = "sandbox fix-retry-3f9a: /home/me/.local/state/beagle/sandbox/fix-retry-3f9a\n  \
               logs: beagle sandbox logs fix-retry-3f9a -f\n";
    let s = started_from_output(out).unwrap();
    assert_eq!(s.id, "fix-retry-3f9a");
    assert!(s.run_dir.ends_with("sandbox/fix-retry-3f9a"));
    assert!(started_from_output("sandbox --evil: /x").is_none());
    assert!(started_from_output("sandbox a-1: relative/path").is_none());
    let run = run_from_state_json(
        r#"{"id":"x","status":"stopped","attempt":2,"stop_reason":"agent_blocked",
            "detail":"which API?","checkpoint":"/r/checkpoint.md","pid":7,
            "stack":[{"url":"https://github.com/acme/widgets/pull/7"},{"url":"javascript:x"}]}"#,
    )
    .unwrap();
    assert_eq!(
        (
            run.status.as_str(),
            run.attempt,
            run.stop_reason.as_deref(),
            run.pid
        ),
        ("stopped", 2, Some("agent_blocked"), 7)
    );
    assert_eq!(run.prs, ["https://github.com/acme/widgets/pull/7"]);
    assert!(run_from_state_json("{}").is_none());
}

/// A ledger line for an answer to alpha's lead: `outcome` `Pending` opens
/// it, `Sent` closes it.
fn relay_line(h: &super::lead::H, outcome: crate::relay::ledger::Outcome) {
    let e = crate::relay::ledger::Entry {
        at: String::new(),
        unix: 0,
        session_id: "s".to_owned(),
        prompt_id: "p1".to_owned(),
        sha256: String::new(),
        chars: 0,
        outcome,
        code: Some("k3f7".to_owned()),
        dialog: false,
        project: Some("alpha".to_owned()),
        task: Some("03-add-retry".to_owned()),
        blocked_at: None,
        answer: None,
        message: None,
        reason: None,
    };
    crate::relay::ledger::append(&h.state(), &e).unwrap();
}

#[test]
fn a_stop_line_waits_for_an_empty_box_and_a_pending_relay_then_is_typed_once() {
    use crate::relay::ledger::{pending_for, Outcome};
    let h = lead_h("");
    run(&h).unwrap();
    let block = h.record("alpha").rex.block_id;
    h.world
        .borrow_mut()
        .screens
        .insert(block.clone(), "❯ the user's draft".to_owned());
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "timeout", "4h used");
    poll(&h);
    assert_eq!(crew_lines(&h), Vec::<String>::new(), "never over a draft");
    assert_eq!(worker(&h).status, "timeout", "the stop itself is handled");
    assert_eq!(worker(&h).untold.len(), 1, "its line is kept");
    poll(&h);
    assert_eq!(crew_lines(&h), Vec::<String>::new());
    // The box empties, but the user's answer to the lead is still pending.
    relay_line(&h, Outcome::Pending);
    assert!(pending_for(&h.state(), "alpha"));
    assert!(!pending_for(&h.state(), "beta"));
    h.world.borrow_mut().screens.remove(&block);
    poll(&h);
    assert_eq!(
        crew_lines(&h),
        Vec::<String>::new(),
        "the answer goes first"
    );
    // Relayed: the stop's line is typed, once.
    relay_line(&h, Outcome::Sent);
    assert!(!pending_for(&h.state(), "alpha"));
    poll(&h);
    poll(&h);
    let lines = crew_lines(&h);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("[crew] Worker sbx-run-1 stopped: timeout."));
    assert_eq!(worker(&h).untold, Vec::<String>::new());
    assert_eq!(actions(&h), ["worker.run ok", "worker.stop_seen ok"]);
}

#[test]
fn a_stop_line_waits_while_the_lead_is_not_running() {
    let h = lead_h("");
    run(&h).unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "timeout", "4h used");
    poll(&h);
    assert_eq!(crew_lines(&h), Vec::<String>::new());
    assert_eq!(worker(&h).untold.len(), 1);
}
