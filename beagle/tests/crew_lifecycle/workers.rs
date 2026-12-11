//! A sandboxed worker's life through crew, in the same world as the main
//! scenario: the real scout store and spools, crew's fake Rex, host and
//! `beagle sandbox`.

use crew::lead::Actor;
use crew::watch::WorkerHooks;

use super::audit;
use super::harness::{Harness, P};

/// A sandboxed worker's life through crew, against the real scout store
/// and spools: the lead runs it, it stops `agent_blocked` (an event on the
/// `sandbox` spool), the watcher tells the lead, the lead asks Matt (a
/// scout block), records his answer under `## Decisions` and resumes it
/// within the caps, it finishes, and `stop --all` stops a second one.
#[test]
#[allow(clippy::too_many_lines)] // one story, told in order
fn a_blocked_sandbox_worker_is_escalated_answered_and_resumed() {
    let h = Harness::new();
    h.ok(&["scout", "new", P, "--title", "Demo project"]);
    h.ok(&[
        "scout",
        "task",
        "add",
        P,
        "first-task",
        "--title",
        "First task",
    ]);
    h.ok(&["scout", "status", P, "active"]);
    h.crew(Actor::User, |c| c.start(P, None)).unwrap();
    let lead = h.lead(P);
    let pid = lead.pid.unwrap();
    h.scout_as_lead(&["task", "start", P, "1"]);
    let mut w = h.watcher_with(WorkerHooks);
    h.tick(&mut w, 1);
    audit(&h);

    // 1. The lead (its pid among the command's parents) runs a worker on
    // its current task, with the sandbox worker's model filled in.
    h.world.borrow_mut().ancestors = vec![pid];
    let plan = h.path("fix.md");
    std::fs::write(&plan, PLAN).unwrap();
    let report = h.crew(Actor::Lead, |c| c.worker_run(&plan, None)).unwrap();
    assert!(
        report[0].starts_with("worker sbx-run-1 started on task 01-first-task"),
        "{report:?}"
    );
    {
        let world = h.world.borrow();
        let (text, project, task) = &world.sandbox_runs[0];
        assert_eq!((project.as_str(), task.as_str()), (P, "01-first-task"));
        assert!(text.contains("model = \"haiku\""), "{text}");
    }
    let workers = crew::worker::workers(&h.lead(P));
    assert_eq!(
        (workers[0].sandbox_id.as_str(), workers[0].status.as_str()),
        ("run-1", "running")
    );
    assert_eq!(
        audit(&h),
        [format!(
            "worker.run ok by lead [{P}] {{\"sandbox_id\":\"run-1\",\"task\":\"01-first-task\",\
             \"model\":\"haiku\",\"effort\":null}}"
        )]
    );

    // 2. It stops agent_blocked: the sandbox's spool event reaches the
    // watcher, which tells the lead (once, whatever the spool repeats).
    h.world
        .borrow_mut()
        .sandbox_stops("run-1", "agent_blocked", "May the client retry on 429?");
    sandbox_event(&h, "blocked");
    sandbox_event(&h, "blocked");
    assert_eq!(
        h.tick(&mut w, 1),
        [format!(
            "{P}: worker sbx-run-1 stopped: agent_blocked (attempt 1)"
        )]
    );
    let told = h
        .typed_text()
        .into_iter()
        .filter(|t| t.starts_with("[crew] Worker sbx-run-1 stopped: agent_blocked"))
        .collect::<Vec<_>>();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("Summary: May the client retry on 429?"),
        "{told:?}"
    );
    assert!(told[0].contains("## Decisions"), "{told:?}");
    assert_eq!(
        audit(&h),
        [
            format!(
                "worker.stop_seen ok by watcher [{P}] {{\"sandbox_id\":\"run-1\",\"attempt\":1,\
                 \"reason\":\"agent_blocked\",\"task\":\"01-first-task\"}}"
            ),
            format!("nudge.sent ok by watcher [{P}] {{\"kind\":\"worker\"}}"),
        ]
    );

    // 3. The question is outside the plan: the lead blocks the task for
    // Matt, and `beagle crew` lists it under Waiting on you.
    h.scout_as_lead(&[
        "task",
        "block",
        P,
        "1",
        "--reason",
        "sbx-run-1: retry on 429?",
    ]);
    let status = h.crew(Actor::User, |c| c.status()).unwrap();
    let [waiting] = &status.waiting_on_you[..] else {
        panic!("{:?}", status.waiting_on_you)
    };
    assert_eq!(
        waiting.question.as_deref(),
        Some("sbx-run-1: retry on 429?")
    );

    // 4. Matt answers in the lead's pane; the lead records it under
    // `## Decisions` and resumes the worker through crew (resume 1 of 2).
    h.scout_as_lead(&["task", "start", P, "1"]);
    let edited = h.path("fix-answered.md");
    std::fs::write(
        &edited,
        format!(
            "{PLAN}\n## Decisions\n\n- 2026-12-11 (user, in lead pane) Q: retry on 429? A: yes.\n"
        ),
    )
    .unwrap();
    let report = h
        .crew(Actor::Lead, |c| c.worker_resume("run-1", Some(&edited)))
        .unwrap();
    assert_eq!(
        report,
        ["worker sbx-run-1 resumed (resume 1 of 2 for task 01)"]
    );
    {
        let world = h.world.borrow();
        let (id, text) = &world.sandbox_resumes[0];
        assert_eq!(id, "run-1");
        assert!(text
            .as_deref()
            .unwrap()
            .contains("Q: retry on 429? A: yes."));
    }
    assert_eq!(
        audit(&h),
        [format!(
            "worker.resume ok by lead [{P}] {{\"sandbox_id\":\"run-1\",\"task\":\"01-first-task\",\
             \"resumes\":1,\"extra_spend_usd\":0.0,\"plan\":true}}"
        )]
    );

    // 5. Attempt 2 finishes: the lead hears it is done, with the PR.
    {
        let mut world = h.world.borrow_mut();
        world.sandbox_stops("run-1", "done", "retries 429 and 503");
        let dir = std::path::PathBuf::from("/runs/run-1");
        world.sandbox_states.get_mut(&dir).unwrap().prs =
            vec!["https://github.com/acme/widgets/pull/7".to_owned()];
    }
    sandbox_event(&h, "done");
    assert_eq!(
        h.tick(&mut w, 1),
        [format!("{P}: worker sbx-run-1 stopped: done (attempt 2)")]
    );
    assert!(h.typed_text().iter().any(|t| t.starts_with(
        "[crew] Worker sbx-run-1 done: retries 429 and 503. PRs: https://github.com/acme/widgets/pull/7."
    )));
    assert_eq!(crew::worker::workers(&h.lead(P))[0].status, "done");
    audit(&h);

    // 6. A second worker runs; `stop --all` stops it, and its `killed`
    // afterwards is only recorded.
    let report = h.crew(Actor::Lead, |c| c.worker_run(&plan, None)).unwrap();
    assert!(
        report[0].starts_with("worker sbx-run-2 started"),
        "{report:?}"
    );
    h.crew(Actor::User, |c| c.stop_all()).unwrap();
    assert_eq!(h.world.borrow().sandboxes_stopped, ["run-2"]);
    let stop_all = audit(&h)
        .into_iter()
        .find(|l| l.starts_with("crew.stop_all"))
        .unwrap();
    assert!(stop_all.contains("\"sandboxes_stopped\":1"), "{stop_all}");
    h.world
        .borrow_mut()
        .sandbox_stops("run-2", "killed", "stopped by the user");
    h.ok(&["crew", "unstop"]);
    let typed_before = h.typed_text().len();
    h.tick(&mut w, 11);
    assert_eq!(
        h.typed_text().len(),
        typed_before,
        "a kill crew asked for is not news"
    );
    assert_eq!(crew::worker::workers(&h.lead(P))[1].status, "killed");
}

/// A plan the scenario's lead hands to a sandboxed worker.
const PLAN: &str =
    "+++\ntitle = \"fix-retry\"\n+++\n\n## Goal\n\nRetry 5xx.\n\n## Budget\n\n2h, $10\n";

/// What the sandbox's runner appends to its spool when a run stops.
fn sandbox_event(h: &Harness, kind: &str) {
    let record = beagle_utils::events::Record {
        v: beagle_utils::events::VERSION,
        id: format!("e-{kind}"),
        time: String::new(),
        tool: "sandbox".to_owned(),
        kind: kind.to_owned(),
        project: "run-1".to_owned(),
        project_title: "fix-retry".to_owned(),
        task: Some("attempt-1".to_owned()),
        task_title: None,
        title: format!("Sandbox · {kind}"),
        subtitle: "run-1".to_owned(),
        body: String::new(),
        link: "beagle://sandbox/run-1".to_owned(),
        rex: None,
    };
    beagle_utils::events::append(&h.events(), &record).unwrap();
}
