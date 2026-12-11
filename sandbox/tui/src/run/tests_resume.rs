//! `resume` against the fake podman: what it refuses, the next attempt's
//! state, the branch it restores (origin or `out/wip.bundle`) and a run
//! that stops and then, resumed, reaches done.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;

use super::fake::{
    assert_stopped, result_line, run_at, write_out, Fake, FakeCred, Opts, Round, Run,
};
use super::folder::{self, Layout, Parent, Status};
use super::resume::{self, Request};
use super::runner::Outcome;
use super::tests_stop::{claude, github, state, stops, turn, AGENT_CHECKPOINT, ID, WIP};
use super::{parse, Cmd};
use crate::budget::Limits;
use crate::stop::StopReason;

const PLAN: &str = include_str!("../../../examples/plan.md");

/// A round that writes its checkpoint and claims done.
fn done() -> Round {
    Box::new(|l: &Layout| {
        write_out(l, "checkpoint.md", AGENT_CHECKPOINT);
        write_out(
            l,
            "stop.json",
            r#"{"reason":"done","summary":"tests pass"}"#,
        );
        result_line(0.01)
    })
}

fn attempt(
    home: tempfile::TempDir,
    rounds: Vec<Round>,
    setup: impl FnOnce(&mut Fake),
    creds: Vec<FakeCred>,
) -> Run {
    run_at(
        home,
        rounds,
        Limits::default(),
        setup,
        Opts::graceful(creds),
    )
}

/// The first attempt: the agent stops blocked after one round.
fn blocked(setup: impl FnOnce(&mut Fake), creds: Vec<FakeCred>) -> Run {
    let home = tempfile::tempdir().unwrap();
    let r = attempt(
        home,
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        setup,
        creds,
    );
    assert_stopped(&r, StopReason::AgentBlocked);
    r
}

fn git_calls(r: &Run) -> Vec<String> {
    r.fake
        .calls
        .iter()
        .filter_map(|c| {
            c.iter()
                .position(|a| a == "git")
                .map(|at| c[at + 1..].join(" "))
        })
        .collect()
}

fn no_runner(_: u32) -> bool {
    false
}

#[test]
fn a_stopped_run_resumes_on_its_pushed_branch_and_reaches_done() {
    let first = blocked(
        |f| f.git.dirty = " M src/client.rs\n".to_owned(),
        vec![claude(), github()],
    );
    let Run { home, layout, .. } = first;
    let n = resume::prepare(&layout, ID, Request::default(), &no_runner).unwrap();
    assert_eq!(n, 2);
    assert_eq!(folder::read_run_toml(&layout).unwrap().attempt, 2);
    let st = folder::read_state(&layout).unwrap();
    assert_eq!((st.status, st.attempt, st.round), (Status::Starting, 2, 1));
    assert!((st.cost_usd - 0.03).abs() < 1e-9, "spend carries over");
    assert_eq!(
        st.parent,
        Some(Parent {
            attempt: 1,
            stop_reason: Some("agent_blocked".into()),
            detail: Some("needs a decision".into()),
            branch: Some(WIP.into()),
            head: Some("1234abc".into()),
            pushed: Some(WIP.into()),
            bundle: false,
        })
    );
    assert!(
        !layout.out().join("stop.json").exists(),
        "the last stop is cleared"
    );

    let second = attempt(home, vec![done()], |_| {}, vec![claude(), github()]);
    assert_stopped(&second, StopReason::Done);
    let calls = git_calls(&second);
    for want in [
        format!("fetch --quiet origin refs/heads/{WIP}:refs/heads/{WIP}"),
        format!("checkout --quiet {WIP}"),
    ] {
        assert!(calls.contains(&want), "{want} in {calls:?}");
    }
    let prompt = &second.fake.prompts[0];
    for want in [
        "This is attempt 2 of sandbox `fix-retry-1a2b`",
        "resumes attempt 1, which stopped: agent_blocked (needs a decision)",
        "fetched from origin, at 1234abc",
        "round 2 of",
        "Ask for the cap",
    ] {
        assert!(prompt.contains(want), "{want} in {prompt}");
    }
    let st = state(&second);
    assert_eq!((st.attempt, st.round), (2, 2));
    assert!((st.cost_usd - 0.04).abs() < 1e-9, "{}", st.cost_usd);
    let saved = fs::read_to_string(second.layout.checkpoint()).unwrap();
    assert!(saved.contains("attempt = 2") && saved.contains("stop_reason = \"done\""));
}

#[test]
fn a_branch_that_was_never_pushed_comes_back_from_the_bundle() {
    let first = blocked(
        |f| f.git.commits = "abcd123 extract the client\n".to_owned(),
        vec![claude()],
    );
    assert_eq!(state(&first).pushed, None);
    let Run { home, layout, .. } = first;
    assert!(layout.out().join("wip.bundle").is_file());
    resume::prepare(&layout, ID, Request::default(), &no_runner).unwrap();
    let parent = folder::read_state(&layout).unwrap().parent.unwrap();
    assert!(parent.bundle && parent.pushed.is_none());

    let second = attempt(home, vec![done()], |f| f.git.fetch_code = 1, vec![claude()]);
    assert_stopped(&second, StopReason::Done);
    let calls = git_calls(&second);
    for want in [
        "bundle verify --quiet /sandbox/out/wip.bundle".to_owned(),
        format!("fetch --quiet /sandbox/out/wip.bundle HEAD:refs/heads/{WIP}"),
        format!("checkout --quiet {WIP}"),
    ] {
        assert!(calls.contains(&want), "{want} in {calls:?}");
    }
    assert!(
        !calls.iter().any(|c| c.contains("origin refs/heads")),
        "{calls:?}"
    );
    assert!(second.fake.prompts[0].contains("restored from out/wip.bundle"));
}

#[test]
fn a_pushed_branch_that_cant_be_fetched_fails_the_attempt() {
    let first = blocked(|_| {}, vec![claude(), github()]);
    let Run { home, layout, .. } = first;
    resume::prepare(&layout, ID, Request::default(), &no_runner).unwrap();
    let second = attempt(home, Vec::new(), |f| f.git.fetch_code = 128, vec![claude()]);
    let Outcome::Failed(why) = &second.outcome else {
        panic!("{:?}", second.outcome);
    };
    assert!(
        why.contains(&format!("`git fetch origin {WIP}` failed")),
        "{why}"
    );
    let st = state(&second);
    assert_eq!((st.status, st.attempt), (Status::Failed, 2));
    resume::prepare(&second.layout, ID, Request::default(), &no_runner)
        .expect("a failed attempt can be resumed again");
}

#[test]
fn a_running_run_is_refused() {
    let first = blocked(|_| {}, vec![claude()]);
    let mut st = state(&first);
    st.status = Status::Running;
    st.pid = 4242;
    folder::write_state(&first.layout, &mut st).unwrap();
    let err = resume::prepare(&first.layout, ID, Request::default(), &|_| true).unwrap_err();
    assert!(
        err.contains("is still running") && err.contains("beagle sandbox stop"),
        "{err}"
    );
    let err = resume::prepare(&first.layout, ID, Request::default(), &no_runner).unwrap_err();
    assert!(err.contains("runner is gone"), "{err}");
    assert_eq!(folder::read_run_toml(&first.layout).unwrap().attempt, 1);
}

#[test]
fn a_done_run_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let r = attempt(home, vec![done()], |_| {}, vec![claude()]);
    assert_stopped(&r, StopReason::Done);
    let err = resume::prepare(&r.layout, ID, Request::default(), &no_runner).unwrap_err();
    assert!(err.contains("ended done"), "{err}");
    assert_eq!(state(&r).attempt, 1);
}

#[test]
fn an_edited_plan_raises_the_budget_the_attempts_used_up() {
    let first = blocked(|_| {}, vec![claude()]);
    let mut st = state(&first);
    st.round = 15;
    st.stop_reason = Some("budget".into());
    folder::write_state(&first.layout, &mut st).unwrap();
    let err = resume::prepare(&first.layout, ID, Request::default(), &no_runner).unwrap_err();
    assert!(
        err.contains("15 of 15 rounds are used") && err.contains("--plan"),
        "{err}"
    );

    let dir = first.home.path();
    let other = dir.join("other.md");
    fs::write(&other, PLAN.replace("acme/widgets", "acme/gadgets")).unwrap();
    let req = Request {
        plan: Some(&other),
        max_rounds: None,
        ..Request::default()
    };
    let err = resume::prepare(&first.layout, ID, req, &no_runner).unwrap_err();
    assert!(err.contains("works on acme/widgets"), "{err}");

    let edited = dir.join("edited.md");
    let text = PLAN.replace("15 iterations", "20 iterations");
    fs::write(&edited, &text).unwrap();
    let req = Request {
        plan: Some(&edited),
        max_rounds: None,
        ..Request::default()
    };
    assert_eq!(resume::prepare(&first.layout, ID, req, &no_runner), Ok(2));
    let st = state(&first);
    assert_eq!((st.round, st.max_rounds), (15, 20));
    assert_eq!(fs::read_to_string(first.layout.plan()).unwrap(), text);
    let run = folder::read_run_toml(&first.layout).unwrap();
    assert_eq!(run.plan, edited.display().to_string());
}

#[test]
fn max_rounds_allows_more_rounds_within_the_plan() {
    let first = blocked(|_| {}, vec![claude()]);
    let mut run = folder::read_run_toml(&first.layout).unwrap();
    run.max_rounds = Some(1);
    fs::write(first.layout.run_toml(), toml::to_string(&run).unwrap()).unwrap();
    let err = resume::prepare(&first.layout, ID, Request::default(), &no_runner).unwrap_err();
    assert!(err.contains("1 of 1 rounds"), "{err}");
    let req = Request {
        plan: None,
        max_rounds: Some(2),
        ..Request::default()
    };
    resume::prepare(&first.layout, ID, req, &no_runner).unwrap();
    assert_eq!(state(&first).max_rounds, 3);
    assert_eq!(
        folder::read_run_toml(&first.layout).unwrap().max_rounds,
        Some(3)
    );
}

#[test]
fn parses_resume() {
    let words = |w: &[&str]| -> Vec<OsString> { w.iter().map(OsString::from).collect() };
    let cmd = |w: &[&str]| parse(&words(w)).unwrap();
    assert_eq!(
        cmd(&[
            "resume",
            "x-1a2b",
            "--plan",
            "e.md",
            "--max-rounds",
            "2",
            "-d"
        ]),
        Ok(Cmd::Resume {
            id: "x-1a2b".into(),
            plan: Some("e.md".into()),
            max_rounds: Some(2),
            detach: true,
            scout: None,
        })
    );
    assert_eq!(
        cmd(&["resume", "x-1a2b"]),
        Ok(Cmd::Resume {
            id: "x-1a2b".into(),
            plan: None,
            max_rounds: None,
            detach: false,
            scout: None,
        })
    );
    assert!(cmd(&["resume"]).is_err());
    assert!(cmd(&["resume", "x-1a2b", "--plan"]).is_err());
    assert!(cmd(&["resume", "x-1a2b", "y-2b3c"]).is_err());
    assert!(cmd(&["resume", "Not An Id"]).is_err());
}
