//! Sandboxed workers: `worker run|resume` under the limits, and the
//! watcher's stop table (each reason, the caps, duplicates).

use std::path::PathBuf;

use super::lead::H;
use crate::audit;
use crate::lead::Actor;
use crate::worker::{workers, Worker};

pub(super) const PLAN: &str =
    "+++\ntitle = \"fix-retry\"\n+++\n\n## Goal\n\nRetry.\n\n## Budget\n\n2h, $10\n";

/// `alpha`'s lead is running and is the caller (its pid among the
/// command's parents).
pub(super) fn lead_h(extra: &str) -> H {
    let h = H::new(extra);
    h.start("alpha").unwrap();
    let pid = h.record("alpha").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![pid];
    h
}

pub(super) fn plan(h: &H, name: &str, text: &str) -> PathBuf {
    let p = h.fx.path(name);
    std::fs::write(&p, text).unwrap();
    p
}

pub(super) fn run(h: &H) -> Result<Vec<String>, String> {
    let p = plan(h, "fix-retry.md", PLAN);
    h.run(Actor::Lead, |c| c.worker_run(&p, None))
}

pub(super) fn actions(h: &H) -> Vec<String> {
    audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action.starts_with("worker.") || l.action == "limit.refused")
        .map(|l| {
            let limit = l.detail.get("limit").and_then(|v| v.as_str()).unwrap_or("");
            format!("{} {} {limit}", l.action, l.result)
                .trim_end()
                .to_owned()
        })
        .collect()
}

pub(super) fn poll(h: &H) -> Vec<String> {
    h.run(Actor::Watcher, |c| c.poll_workers())
}

pub(super) fn worker(h: &H) -> Worker {
    workers(&h.record("alpha")).remove(0)
}

pub(super) fn crew_lines(h: &H) -> Vec<String> {
    h.typed()
        .into_iter()
        .filter(|t| t.starts_with("[crew] Worker"))
        .collect()
}

#[test]
fn a_lead_runs_a_worker_on_its_task_with_the_worker_model() {
    let h = lead_h("");
    let report = run(&h).unwrap();
    assert!(
        report[0].starts_with("worker sbx-run-1 started on task 03-add-retry"),
        "{report:?}"
    );
    let w = h.world.borrow();
    let (text, project, task) = &w.sandbox_runs[0];
    assert_eq!((project.as_str(), task.as_str()), ("alpha", "03-add-retry"));
    assert!(text.contains("model = \"haiku\""), "{text}");
    drop(w);
    let wk = worker(&h);
    assert_eq!(wk.sandbox_id, "run-1");
    assert_eq!(wk.status, "running");
    assert!((wk.budget_usd - 10.0).abs() < 1e-9);
    assert_eq!(actions(&h), ["worker.run ok"]);
    // `stop --all` finds it (running_sandboxes reads the same entries).
    assert_eq!(
        crate::lead::running_sandboxes(&h.record("alpha")),
        ["run-1"]
    );
}

#[test]
fn only_a_lead_runs_workers_and_at_most_max_workers_per_lead() {
    let h = lead_h("");
    let p = plan(&h, "p.md", PLAN);
    for actor in [Actor::User, Actor::Manager, Actor::Watcher] {
        let e = h.run(actor, |c| c.worker_run(&p, None)).unwrap_err();
        assert!(e.contains("only a lead"), "{e}");
    }
    run(&h).unwrap();
    let e = run(&h).unwrap_err();
    assert!(e.contains("max_workers_per_lead = 1"), "{e}");
    assert_eq!(
        actions(&h),
        [
            "limit.refused refused role",
            "limit.refused refused role",
            "limit.refused refused role",
            "worker.run ok",
            "limit.refused refused max_workers_per_lead",
        ]
    );
    assert_eq!(h.world.borrow().sandbox_runs.len(), 1);
}

#[test]
fn a_plan_that_fails_its_check_or_a_failed_run_starts_nothing() {
    let h = lead_h("");
    h.world.borrow_mut().plan_problems = Some("## Goal: empty".to_owned());
    assert!(run(&h).unwrap_err().contains("## Goal: empty"));
    h.world.borrow_mut().plan_problems = None;
    h.world.borrow_mut().sandbox_fails = Some("podman machine is down".to_owned());
    assert!(run(&h).unwrap_err().contains("podman machine is down"));
    assert_eq!(workers(&h.record("alpha")).len(), 0);
    assert_eq!(actions(&h), ["worker.run error", "worker.run error"]);
}

#[test]
fn stop_refuses_run_and_resume() {
    let h = lead_h("");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "agent_blocked", "which API?");
    poll(&h);
    h.state().set_stop(0, "user").unwrap();
    assert!(run(&h).unwrap_err().contains("kill switch"));
    let e = h
        .run(Actor::Lead, |c| c.worker_resume("run-1", None))
        .unwrap_err();
    assert!(e.contains("kill switch"), "{e}");
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 0);
}

#[test]
fn agent_blocked_goes_to_the_lead_who_answers_and_resumes_within_the_cap() {
    let h = lead_h("");
    run(&h).unwrap();
    for attempt in 1..=3 {
        h.world
            .borrow_mut()
            .sandbox_stops("run-1", "agent_blocked", "retry on 429 too?");
        poll(&h);
        let line = crew_lines(&h).pop().unwrap();
        assert!(
            line.contains("stopped: agent_blocked. Summary: retry on 429 too?"),
            "{line}"
        );
        assert!(line.contains("## Decisions"), "{line}");
        let edited = plan(
            &h,
            "edited.md",
            &format!("{PLAN}\n## Decisions\n\n- 2026-12-11 (lead) Q: 429? A: yes.\n"),
        );
        let resumed = h.run(Actor::Lead, |c| {
            c.worker_resume("sbx-run-1".trim_start_matches("sbx-"), Some(&edited))
        });
        if attempt < 3 {
            assert!(resumed.unwrap()[0].contains(&format!("resume {attempt} of 2")));
        } else {
            let e = resumed.unwrap_err();
            assert!(e.contains("2 of 2 resumes for task 03 are used"), "{e}");
            assert!(e.contains("blocked for the user"), "{e}");
        }
    }
    let w = h.world.borrow();
    assert_eq!(w.sandbox_resumes.len(), 2);
    assert!(w.sandbox_resumes[0]
        .1
        .as_deref()
        .unwrap()
        .contains("Q: 429? A: yes."));
    assert_eq!(w.blocked.len(), 1);
    drop(w);
    assert_eq!(worker(&h).resumes, 2);
    assert!(actions(&h).ends_with(&[
        "worker.stop_seen ok".to_owned(),
        "limit.refused refused max_auto_resumes".to_owned()
    ]));
}

#[test]
fn extra_spend_is_held_to_max_extra_spend_per_task() {
    let bigger = PLAN.replace("$10", "$25");
    // Default allowance 0: a bigger Budget is refused and blocked.
    let h = lead_h("");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "budget", "spent $10");
    poll(&h);
    let p = plan(&h, "bigger.md", &bigger);
    let e = h
        .run(Actor::Lead, |c| c.worker_resume("run-1", Some(&p)))
        .unwrap_err();
    assert!(e.contains("adds $15.00"), "{e}");
    assert_eq!(h.world.borrow().blocked.len(), 1);
    // An allowance of $20: allowed once, then the next $15 is too much.
    let h = lead_h("\n[workers.sandbox]\nmax_extra_spend = 20.0\nmax_auto_resumes = 5\n");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "budget", "spent $10");
    poll(&h);
    let p = plan(&h, "bigger.md", &bigger);
    h.run(Actor::Lead, |c| c.worker_resume("run-1", Some(&p)))
        .unwrap();
    assert!((worker(&h).extra_spend_usd - 15.0).abs() < 1e-9);
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "budget", "spent $25");
    poll(&h);
    let p = plan(&h, "more.md", &PLAN.replace("$10", "$40"));
    let e = h
        .run(Actor::Lead, |c| c.worker_resume("run-1", Some(&p)))
        .unwrap_err();
    assert!(e.contains("$15.00 of $20.00 extra is used"), "{e}");
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 1);
}

#[test]
fn only_the_owning_lead_resumes_a_worker() {
    let h = lead_h("");
    run(&h).unwrap();
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "agent_blocked", "?");
    poll(&h);
    h.start("beta").unwrap();
    let beta = h.record("beta").pid.unwrap();
    h.world.borrow_mut().ancestors = vec![beta];
    let e = h
        .run(Actor::Lead, |c| c.worker_resume("run-1", None))
        .unwrap_err();
    assert!(e.contains("not a worker of `beta`"), "{e}");
    let e = h
        .run(Actor::User, |c| c.worker_resume("run-1", None))
        .unwrap_err();
    assert!(e.contains("only a lead"), "{e}");
    assert_eq!(h.world.borrow().sandbox_resumes.len(), 0);
}

#[test]
fn auto_resume_lists_only_resumable_reasons() {
    let h = H::new("");
    for (value, ok) in [
        ("false", true),
        ("[]", true),
        ("[\"killed\", \"no_progress\"]", true),
        ("true", false),
        ("[\"blocked_auth\"]", false),
        ("[\"agent_blocked\"]", false),
        ("[\"nonsense\"]", false),
    ] {
        let text = h.fx.toml() + &format!("\n[workers.sandbox]\nauto_resume = {value}\n");
        let path = h.fx.write(&text);
        assert_eq!(crate::config::load(&path).is_ok(), ok, "{value}");
    }
}

#[test]
fn budget_and_task_keys() {
    use crate::worker::{budget_usd, task_key, DEFAULT_BUDGET_USD};
    assert!((budget_usd(PLAN) - 10.0).abs() < 1e-9);
    assert!((budget_usd("## Goal\n\n$5\n") - DEFAULT_BUDGET_USD).abs() < 1e-9);
    assert!((budget_usd("## Budget\n\n4h, $12.5, 4 CPUs\n") - 12.5).abs() < 1e-9);
    assert_eq!(task_key("03-add-retry"), "03");
    assert_eq!(task_key("3"), "03");
    assert_eq!(task_key("add-retry"), "add-retry");
}

#[test]
fn worker_commands_parse() {
    use crate::cli::{parse, Command};
    use crate::worker::cli::Worker as W;
    let p = |args: &[&str]| parse(args.iter().map(std::ffi::OsString::from).collect());
    assert_eq!(
        p(&["worker", "run", "plan.md", "--task", "03"]).unwrap(),
        Command::Worker(W::Run {
            plan: "plan.md".to_owned(),
            task: Some("03".to_owned())
        })
    );
    assert_eq!(
        p(&["worker", "resume", "sbx-a-1", "--plan=b.md"]).unwrap(),
        Command::Worker(W::Resume {
            id: "sbx-a-1".to_owned(),
            plan: Some("b.md".to_owned())
        })
    );
    for bad in [
        &["worker"][..],
        &["worker", "run"],
        &["worker", "run", "a.md", "--plan", "b"],
        &["worker", "resume", "x", "--task", "1"],
        &["worker", "run", "a.md", "--task", "1", "--task", "2"],
        &["worker", "stop", "x"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}
