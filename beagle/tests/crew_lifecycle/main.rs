//! `beagle crew` end to end: one project's whole life, from a checked
//! config to a retired lead and the kill switch, against a real scout
//! store (this package's `beagle scout`) and crew's fake Rex and host.
//!
//! It lives here, not in crew's crate, because crew may not link scout
//! (`docs/LAYOUT.md` rule 4) and `beagle` links both: the test gets the
//! real `beagle` binary, so scout writes its own files and event spool and
//! crew reads them the way it does on a machine. A change to crew or scout
//! selects this package's tests (`scripts/ci/affected.mjs`).
//!
//! After every step it checks the scout files, crew's records, the window
//! labels, and the exact audit lines (action, result, who asked).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests
// `Crew::status` as a path doesn't meet `Harness::crew`'s higher-ranked bound.
#![allow(clippy::redundant_closure_for_method_calls)]

mod harness;
mod workers;

use crew::lead::Actor;
use crew::rules::{tool_rules, Session};
use crew::state::LeadState;
use harness::{audit, Harness, OTHER, P, REX};

/// The detail crew writes for a lead (re)launch, minus the prompt hash.
fn launched(action: &str, by: &str, pid: u32, window: &str, extra: &str) -> String {
    format!(
        "{action} ok by {by} [{P}] {{\"pid\":{pid},\"model\":\"opus\",\"effort\":\"high\",\
         \"window\":\"{window}\",\"role_prompt_sha256\":\"<sha>\"{extra}}}"
    )
}

/// The `rules.applied` line every lead launch writes first: the demo
/// folder has no origin, so the default (never merge).
fn rules_applied(by: &str) -> String {
    format!(
        "rules.applied ok by {by} [{P}] {{\"repo\":null,\"file\":null,\"mode\":\"never\",\
         \"admin\":false,\"legacy_merge_on_green\":false}}"
    )
}

#[test]
#[allow(clippy::too_many_lines)] // one story, told in order
fn a_project_runs_from_config_check_to_retired_lead_and_kill_switch() {
    let h = Harness::new();

    // 1. The config passes `beagle crew config check` (the real CLI).
    let out = h.ok(&["crew", "config", "check"]);
    assert!(
        out.starts_with("# ") && out.contains(": ok (defaults filled in)"),
        "{out}"
    );

    // The scout store: project P with one task, plus a second open project.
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
    h.ok(&["scout", "new", OTHER, "--title", "Later project"]);
    h.ok(&["scout", "status", OTHER, "active"]);
    assert_eq!(h.status_of("project.md"), "active");
    assert_eq!(h.status_of("tasks/01-first-task.md"), "todo");

    // 2. The manager starts: window `manager`, name crew-manager-crew-e2e (its own crew's label), its model.
    h.crew(Actor::User, |c| c.manager(false)).unwrap();
    let manager = h.manager();
    assert_eq!(manager.state, LeadState::Alive);
    assert_eq!(manager.name, "crew-manager-crew-e2e");
    let argv = h.argv(&manager.rex.window_id).join(" ");
    assert!(
        argv.contains(" --name crew-manager-crew-e2e --model sonnet --effort medium "),
        "{argv}"
    );
    assert_eq!(h.labels(), ["manager"]);
    let mpid = manager.pid.unwrap();
    assert_eq!(
        audit(&h),
        [format!(
            "manager.start ok by user {{\"pid\":{mpid},\"model\":\"sonnet\",\"effort\":\"medium\",\
             \"window\":\"manager\",\"role_prompt_sha256\":\"<sha>\"}}"
        )]
    );

    // 3. The lead for P starts: window `P · idle`, name lead-P, the lead
    // role's model, effort and tool rules, in the project's folder.
    let report = h.crew(Actor::User, |c| c.start(P, None)).unwrap();
    assert!(
        report[0].starts_with(&format!("{P}: lead started")),
        "{report:?}"
    );
    let lead = h.lead(P);
    assert_eq!(lead.state, LeadState::Alive);
    assert_eq!(lead.name, format!("lead-{P}"));
    assert_eq!(
        (lead.model.as_str(), lead.effort.as_deref()),
        ("opus", Some("high"))
    );
    assert_eq!(lead.dir, h.path(P).canonicalize().unwrap());
    let argv = h.argv(&lead.rex.window_id);
    let state_root = h.path("state");
    let rules = tool_rules(
        &h.config,
        Session::Lead(P),
        &h.config_path,
        Some(&state_root),
    )
    .args();
    assert_eq!(
        argv[1..3],
        ["--session-id".to_owned(), lead.session_id.clone()]
    );
    assert_eq!(
        argv[3..9],
        ["--name", &lead.name, "--model", "opus", "--effort", "high"]
    );
    assert_eq!(argv[argv.len() - rules.len()..], rules[..]);
    assert_eq!(h.labels(), [format!("{P} · idle"), "manager".to_owned()]);
    let pid = lead.pid.unwrap();
    assert_eq!(
        audit(&h),
        [
            rules_applied("user"),
            launched("lead.start", "user", pid, &format!("{P} · idle"), ""),
            format!("nudge.sent ok by user [{P}] {{\"kind\":\"brief\"}}"),
        ]
    );

    // The watcher follows scout's spool from here on.
    let mut w = h.watcher();
    assert_eq!(h.tick(&mut w, 1), Vec::<String>::new());

    // 4. The lead starts task 01: the window follows the task.
    h.scout_as_lead(&["task", "start", P, "1"]);
    assert_eq!(h.status_of("tasks/01-first-task.md"), "working");
    assert!(h
        .scout_file("tasks/01-first-task.md")
        .contains(&lead.session_id));
    let task_label = format!("{P} · 01 first-task");
    assert_eq!(
        h.tick(&mut w, 1),
        [format!("{P}: window renamed to \"{task_label}\"")]
    );
    assert_eq!(h.labels(), [task_label.clone(), "manager".to_owned()]);
    assert_eq!(h.lead(P).window_label, task_label);
    assert_eq!(
        audit(&h),
        [format!(
            "window.rename ok by watcher [{P}] {{\"from\":\"{P} · idle\",\"to\":\"{task_label}\"}}"
        )]
    );

    // 5. The task blocks: `beagle crew` shows it under Waiting on you.
    h.scout_as_lead(&["task", "block", P, "1", "--reason", "Which database?"]);
    assert_eq!(h.status_of("tasks/01-first-task.md"), "blocked");
    // The watcher tells the manager once, from scout's `blocked` event.
    assert_eq!(
        h.tick(&mut w, 1),
        [format!("needs you: told the manager ({P} 01-first-task)")]
    );
    // The block's code: a hash of the block, as `beagle crew --json` shows it.
    let status = h.crew(Actor::User, |c| c.status()).unwrap();
    let code = status.waiting_on_you[0].code.clone().unwrap();
    assert_eq!(code.len(), 4, "{code}");
    assert_eq!(
        h.typed_text()
            .iter()
            .rev()
            .find(|t| t.starts_with("[crew]"))
            .map(String::as_str),
        Some(
            format!(
                "[crew] needs you: 1 block waits on the user: new: {P} 01-first-task \"First \
                 task\": Which database? [{code}]. Ask the user once, in one message: one \
                 plain line per block (project, task, question), the codes at the end, as \
                 \"Answer with: {code} <answer>\". Never one message per block. They answer \
                 here in plain words or with the codes; crew relays each."
            )
            .as_str()
        )
    );
    assert_eq!(
        audit(&h),
        ["nudge.sent ok by watcher {\"kind\":\"needs_you\"}"]
    );
    assert_eq!(h.tick(&mut w, 60), Vec::<String>::new(), "once per block");
    let status = h.crew(Actor::User, |c| c.status()).unwrap();
    assert_eq!(status.manager.state, "alive");
    let rows: Vec<_> = status
        .projects
        .iter()
        .map(|p| {
            (
                p.project.as_str(),
                p.lead.state,
                p.task.as_ref().map(|t| t.status),
            )
        })
        .collect();
    assert_eq!(rows, [(P, "alive", Some("blocked")), (OTHER, "none", None)]);
    let [waiting] = &status.waiting_on_you[..] else {
        panic!("{:?}", status.waiting_on_you)
    };
    assert_eq!(
        (waiting.project.as_str(), waiting.task.id.as_str()),
        (P, "01-first-task")
    );
    assert_eq!(waiting.question.as_deref(), Some("Which database?"));
    assert_eq!(waiting.go_to, format!("{REX} · {task_label}"));
    let table = crew::status::render::table(&status);
    assert!(
        table.contains("\nWaiting on you (1)\n  demo 01 First task ("),
        "{table}"
    );
    assert!(table.contains("\n    Which database?\n    go to: crew-e2e · demo · 01 first-task\n"));
    assert_eq!(audit(&h), Vec::<String>::new(), "status changes nothing");

    // 6. Matt answers; the task resumes and finishes: the window goes idle.
    h.scout_as_lead(&["log", P, "--task", "1", "answer: sqlite"]);
    h.scout_as_lead(&["task", "start", P, "1"]);
    h.scout_as_lead(&["task", "done", P, "1"]);
    assert_eq!(h.status_of("tasks/01-first-task.md"), "done");
    assert_eq!(
        h.tick(&mut w, 1),
        [format!("{P}: window renamed to \"{P} · idle\"")]
    );
    assert_eq!(h.labels(), [format!("{P} · idle"), "manager".to_owned()]);
    let status = h.crew(Actor::User, |c| c.status()).unwrap();
    assert!(
        status.waiting_on_you.is_empty(),
        "{:?}",
        status.waiting_on_you
    );
    assert_eq!(
        audit(&h),
        [format!(
            "window.rename ok by watcher [{P}] {{\"from\":\"{task_label}\",\"to\":\"{P} · idle\"}}"
        )]
    );

    // 7. The lead is killed: the watcher resumes it within 10 s, the same
    // session, counted against [leads] max_restarts_per_day (3).
    let idle = format!("{P} · idle");
    let mut pid = pid;
    for n in 1..=3 {
        h.world.borrow_mut().kill9(pid);
        let log = h.tick(&mut w, 10);
        let rec = h.lead(P);
        assert_eq!(rec.state, LeadState::Alive, "kill {n}: {log:?}");
        assert_eq!(rec.session_id, lead.session_id);
        assert_eq!(rec.restarts.len(), n);
        assert_eq!(
            (
                rec.restarts[n - 1].by.as_str(),
                rec.restarts[n - 1].exit_code
            ),
            ("watcher", Some(137))
        );
        let new = rec.pid.unwrap();
        assert_ne!(new, pid);
        pid = new;
        assert_eq!(h.labels(), [idle.clone(), "manager".to_owned()]);
        // The first round also tells the manager the task closed.
        let mut want = vec![
            rules_applied("watcher"),
            launched("lead.resume", "watcher", pid, &idle, ",\"exit_code\":137"),
            format!("nudge.sent ok by watcher [{P}] {{\"kind\":\"restart\"}}"),
        ];
        if n == 1 {
            want.push("nudge.sent ok by watcher {\"kind\":\"status\"}".to_owned());
        }
        assert_eq!(audit(&h), want);
    }
    // A fourth crash in a day is over the cap: left dead, and the refusal
    // is audited. The user brings it back (not counted).
    h.world.borrow_mut().kill9(pid);
    let log = h.tick(&mut w, 10);
    assert!(
        log.iter().any(|l| l.contains("max_restarts_per_day = 3")),
        "{log:?}"
    );
    assert_eq!(h.lead(P).state, LeadState::Dead);
    assert_eq!(
        h.labels(),
        [idle.clone(), "manager".to_owned()],
        "its window stays"
    );
    assert_eq!(
        audit(&h),
        [format!(
            "limit.refused refused by watcher [{P}] {{\"exit_code\":137,\"why\":\"3 automatic \
             restart(s) in 24 h, the cap ([leads] max_restarts_per_day = 3)\",\
             \"limit\":\"max_restarts_per_day\"}}"
        )]
    );
    h.crew(Actor::User, |c| c.lead(P, false)).unwrap();
    let rec = h.lead(P);
    assert_eq!((rec.state, rec.restarts.len()), (LeadState::Alive, 4));
    assert_eq!(rec.restarts[3].by, "user");
    pid = rec.pid.unwrap();
    assert_eq!(
        audit(&h),
        [
            rules_applied("user"),
            launched("lead.resume", "user", pid, &idle, ",\"exit_code\":null"),
            format!("nudge.sent ok by user [{P}] {{\"kind\":\"restart\"}}"),
        ]
    );

    // 8. The project is marked done: the watcher retires the lead after
    // its handoff (the fake lead runs `beagle crew ready`) and tells the
    // manager.
    h.ok(&["scout", "status", P, "done"]);
    assert_eq!(h.status_of("project.md"), "done");
    let log = h.tick(&mut w, 1);
    assert!(
        log.last().unwrap().contains("lead retired; window closed"),
        "{log:?}"
    );
    assert_eq!(h.labels(), ["manager"]);
    assert!(h.state().read_lead(P).unwrap().is_none());
    let retired = std::fs::read_dir(h.path("state/leads/retired"))
        .unwrap()
        .count();
    assert_eq!(retired, 1);
    assert_eq!(
        audit(&h),
        [
            format!(
                "window.rename ok by watcher [{P}] {{\"from\":\"{idle}\",\"to\":\"{P} · retiring\"}}"
            ),
            format!("nudge.sent ok by watcher [{P}] {{\"kind\":\"retire\"}}"),
            format!(
                "lead.stop ok by watcher [{P}] {{\"pid\":{pid},\"handoff\":null,\
                 \"sigterm\":false,\"exit_code\":0}}"
            ),
            format!("lead.retire ok by watcher [{P}] {{\"timed_out\":false,\"asked\":true}}"),
            // The manager hears it in one line.
            "nudge.sent ok by watcher {\"kind\":\"retire\"}".to_owned(),
        ]
    );

    // 9. stop --all: STOP first, then the manager; a new start is refused
    // (through crew and through the real CLI) and the watcher idles.
    h.crew(Actor::User, |c| c.stop_all()).unwrap();
    assert!(h.state().stop_latched());
    assert_eq!(h.manager().state, LeadState::Stopped);
    assert_eq!(h.labels(), Vec::<String>::new());
    assert_eq!(
        audit(&h),
        [
            "killswitch.on ok by user {\"already_set\":false,\"by\":\"stop --all\"}".to_owned(),
            format!(
                "manager.stop ok by user {{\"pid\":{mpid},\"handoff\":null,\"sigterm\":false,\
                 \"exit_code\":0}}"
            ),
            "crew.stop_all ok by user {\"leads_stopped\":0,\"manager_stopped\":true,\
             \"sandboxes_stopped\":0,\"handoffs_asked\":0,\"handoffs_timed_out\":0,\
             \"unknown_windows_left\":0,\"session_closed\":true}"
                .to_owned(),
        ]
    );
    let err = h.crew(Actor::User, |c| c.start(OTHER, None)).unwrap_err();
    assert!(err.starts_with("the kill switch is on"), "{err}");
    let cli = h.beagle(&["crew", "start", OTHER]);
    assert_eq!(cli.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&cli.stderr).contains("the kill switch is on"));
    assert_eq!(h.labels(), Vec::<String>::new(), "nothing started");
    let stopped = format!("limit.refused refused by user [{OTHER}] {{\"limit\":\"STOP\"}}");
    assert_eq!(audit(&h), [stopped.clone(), stopped]);
    assert_eq!(
        h.tick(&mut w, 1),
        ["STOP is set: doing nothing until it is removed"]
    );

    // 10. unstop (the real CLI): starts work again.
    let out = h.ok(&["crew", "unstop"]);
    assert!(out.starts_with("STOP cleared"), "{out}");
    assert!(!h.state().stop_latched());
    assert_eq!(audit(&h), ["killswitch.off ok by user {\"was_set\":true}"]);
    h.crew(Actor::User, |c| c.start(OTHER, None)).unwrap();
    assert_eq!(h.labels(), [format!("{OTHER} · idle")]);

    // `beagle crew audit --json` reads back exactly what crew wrote.
    let cli: Vec<crew::audit::Line> = h
        .ok(&["crew", "audit", "--json"])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(cli, crew::audit::read(&h.state()));
}
