//! The runner's phone pushes against the fake podman and a temp spool:
//! one record per stop by reason, the draft PRs from the checkpoint,
//! nothing for `killed`, `failed` when the runner gives up, and once per
//! attempt.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;

use beagle_utils::events::{self, Record};

use super::super::fake::{
    assert_stopped, result_line, run_at, run_opts, write_out, Fake, Opts, Round, Run,
};
use super::super::folder::{self, Layout};
use super::super::resume::{self, Request};
use super::super::runner::Outcome;
use super::super::tests_stop::{claude, github, stops, turn, AGENT_CHECKPOINT, ID};
use super::Announce;
use crate::budget::Limits;
use crate::push::{self, TOOL};
use crate::stop::StopReason;

/// The sandbox records in the run's temp spool.
fn spool(r: &Run) -> Vec<Record> {
    let path = events::spool(&r.home.path().join("events"), TOOL);
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// `kind` for each record, in order.
fn kinds(r: &Run) -> Vec<String> {
    spool(r).into_iter().map(|rec| rec.kind).collect()
}

/// The one record of `kind`.
fn only(r: &Run, kind: &str) -> Record {
    let mut found: Vec<Record> = spool(r).into_iter().filter(|x| x.kind == kind).collect();
    assert_eq!(found.len(), 1, "one {kind}: {:?}", kinds(r));
    found.remove(0)
}

fn graceful(rounds: Vec<Round>, setup: impl FnOnce(&mut Fake)) -> Run {
    let opts = Opts::graceful(vec![claude(), github()]);
    run_opts(rounds, Limits::default(), setup, opts)
}

/// A round that saves a checkpoint listing two draft PRs and claims done.
fn done_with_prs() -> Round {
    Box::new(|l: &Layout| {
        let text =
            AGENT_CHECKPOINT.replacen("iteration = 1\n", "iteration = 1\nprs = [41, 42]\n", 1);
        write_out(l, "checkpoint.md", &text);
        write_out(
            l,
            "stop.json",
            r#"{"reason":"done","summary":"tests pass"}"#,
        );
        result_line(0.01)
    })
}

#[test]
fn a_blocked_stop_pushes_blocked_with_the_reason_and_next_step() {
    let r = graceful(vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)], |_| {});
    assert_stopped(&r, StopReason::AgentBlocked);
    assert_eq!(kinds(&r), ["started", "blocked"]);
    let rec = only(&r, push::BLOCKED);
    assert_eq!(rec.title, "Sandbox · blocked");
    assert_eq!(rec.link, format!("beagle://sandbox/{ID}"));
    assert_eq!(
        (rec.project.as_str(), rec.task.as_deref()),
        (ID, Some("attempt-1"))
    );
    assert_eq!(rec.project_title, "fix-retry");
    assert!(
        rec.body
            .starts_with("The agent needs a decision: needs a decision."),
        "{}",
        rec.body
    );
    assert!(rec.body.contains(&format!(
        "Next: read the checkpoint, answer in the plan, then `beagle sandbox resume {ID}`."
    )));
}

#[test]
fn done_pushes_the_pr_count_and_the_first_pr() {
    let r = graceful(vec![done_with_prs()], |_| {});
    assert_stopped(&r, StopReason::Done);
    let rec = only(&r, push::DONE);
    assert_eq!(
        rec.body,
        "fix-retry\n2 draft PRs.\nhttps://github.com/acme/widgets/pull/41"
    );
}

#[test]
fn done_without_listed_prs_says_none() {
    let round: Round = Box::new(|l: &Layout| {
        write_out(l, "checkpoint.md", AGENT_CHECKPOINT);
        write_out(
            l,
            "stop.json",
            r#"{"reason":"done","summary":"tests pass"}"#,
        );
        result_line(0.01)
    });
    let r = graceful(vec![round], |_| {});
    assert_stopped(&r, StopReason::Done);
    assert_eq!(only(&r, push::DONE).body, "fix-retry\nNo PRs.");
}

#[test]
fn a_budget_stop_pushes_failed() {
    let limits = Limits {
        iterations: 1,
        ..Limits::default()
    };
    let opts = Opts::graceful(vec![claude()]);
    let r = run_opts(
        vec![Box::new(|_: &Layout| result_line(0.01))],
        limits,
        |_| {},
        opts,
    );
    assert_stopped(&r, StopReason::Budget);
    let rec = only(&r, push::FAILED);
    assert!(
        rec.body.starts_with("Hit its spend or iteration limit"),
        "{}",
        rec.body
    );
    assert!(rec.body.contains("raise the plan's Budget"));
}

#[test]
fn killed_sends_nothing_but_the_start() {
    let round: Round = Box::new(|l: &Layout| {
        fs::write(l.stop_request(), "now").unwrap();
        result_line(0.01)
    });
    let r = graceful(vec![round], |_| {});
    assert_stopped(&r, StopReason::Killed);
    assert_eq!(kinds(&r), ["started"]);
}

#[test]
fn a_runner_that_fails_pushes_failed() {
    let first = graceful(vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)], |_| {});
    let Run { home, layout, .. } = first;
    resume::prepare(&layout, ID, Request::default(), &|_| false).unwrap();
    let opts = Opts::graceful(vec![claude()]);
    let second = run_at(
        home,
        Vec::new(),
        Limits::default(),
        |f| f.git.fetch_code = 128,
        opts,
    );
    assert!(
        matches!(second.outcome, Outcome::Failed(_)),
        "{:?}",
        second.outcome
    );
    let failed: Vec<Record> = spool(&second)
        .into_iter()
        .filter(|x| x.kind == push::FAILED)
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].task.as_deref(), Some("attempt-2"));
    assert!(
        failed[0].body.starts_with("The runner crashed: "),
        "{}",
        failed[0].body
    );
}

#[test]
fn each_kind_goes_once_per_attempt() {
    let first = graceful(vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)], |_| {});
    let state = folder::read_state(&first.layout).unwrap();
    let examples_plan = include_str!("../../../examples/plan.md");
    let checked_repo = super::super::plan_info::Repo {
        owner: "acme".to_owned(),
        name: "widgets".to_owned(),
        base: "main".to_owned(),
        login: None,
    };
    let dir = first.home.path().join("events");
    let again = Announce {
        dir: Some(&dir),
        layout: &first.layout,
        id: ID,
        plan: examples_plan,
        repo: &checked_repo,
    };
    again.stopped(&state, StopReason::AgentBlocked);
    assert_eq!(
        kinds(&first),
        ["started", "blocked"],
        "the same attempt again"
    );

    let Run { home, layout, .. } = first;
    resume::prepare(&layout, ID, Request::default(), &|_| false).unwrap();
    let opts = Opts::graceful(vec![claude(), github()]);
    let rounds = vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)];
    let second = run_at(home, rounds, Limits::default(), |_| {}, opts);
    assert_stopped(&second, StopReason::AgentBlocked);
    let tasks: Vec<(String, Option<String>)> = spool(&second)
        .into_iter()
        .map(|x| (x.kind, x.task))
        .collect();
    let attempt = |n: u32| Some(format!("attempt-{n}"));
    assert_eq!(
        tasks,
        [
            ("started".to_owned(), attempt(1)),
            ("blocked".to_owned(), attempt(1)),
            ("started".to_owned(), attempt(2)),
            ("blocked".to_owned(), attempt(2)),
        ]
    );
}

#[test]
fn no_spool_sends_nothing() {
    let r = graceful(vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)], |_| {});
    let state = folder::read_state(&r.layout).unwrap();
    let repo = super::super::plan_info::Repo {
        owner: "acme".to_owned(),
        name: "widgets".to_owned(),
        base: "main".to_owned(),
        login: None,
    };
    fs::remove_dir_all(r.home.path().join("events")).unwrap();
    let off = Announce {
        dir: None,
        layout: &r.layout,
        id: ID,
        plan: "",
        repo: &repo,
    };
    off.stopped(&state, StopReason::AgentBlocked);
    assert_eq!(kinds(&r), Vec::<String>::new());
}
