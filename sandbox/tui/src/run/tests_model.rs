//! The plan's `model` and `effort` against the fake podman: on every
//! `claude -p` (rounds and the checkpoint turn), in `state.json`, and kept
//! or changed by `resume`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;

use super::fake::{assert_stopped, run_at, Opts, Run};
use super::folder::{self, Layout};
use super::resume::{self, Request};
use super::tests_stop::{claude, github, state, stops, turn, AGENT_CHECKPOINT, ID};
use crate::budget::Limits;
use crate::stop::StopReason;

const PLAN: &str = include_str!("../../../examples/plan.md");

/// The example plan with `lines` added to its frontmatter.
fn plan_with(lines: &str) -> String {
    PLAN.replacen("+++\n", &format!("+++\n{lines}\n"), 1)
}

/// One attempt that stops `agent_blocked` and takes the checkpoint turn,
/// in a run folder made from `plan` when `home` has none yet.
fn blocked_attempt(home: tempfile::TempDir, plan: &str) -> Run {
    let layout = Layout::new(home.path(), ID);
    if !layout.root.exists() {
        let toml = folder::RunToml {
            id: ID.to_owned(),
            plan: "plan.md".to_owned(),
            repo: "acme/widgets".to_owned(),
            max_rounds: None,
            attempt: 1,
            image: "beagle-sandbox:test".to_owned(),
            scout_project: None,
            scout_task: None,
            github_login: None,
            github_why: None,
        };
        folder::create(&layout, plan, &toml).unwrap();
    }
    let r = run_at(
        home,
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        Limits::default(),
        |_| {},
        Opts::graceful(vec![claude(), github()]),
    );
    assert_stopped(&r, StopReason::AgentBlocked);
    r
}

/// Every `claude -p` podman ran, joined.
fn claude_calls(r: &Run) -> Vec<String> {
    r.fake
        .calls
        .iter()
        .filter(|c| c.iter().any(|w| w == "claude"))
        .map(|c| c.join(" "))
        .collect()
}

fn runner_log(r: &Run) -> String {
    fs::read_to_string(r.layout.runner_log()).unwrap_or_default()
}

#[test]
fn without_model_or_effort_claude_runs_unchanged() {
    let r = blocked_attempt(tempfile::tempdir().unwrap(), PLAN);
    let calls = claude_calls(&r);
    assert_eq!(calls.len(), 2, "the round and the checkpoint turn");
    assert!(
        calls[0].ends_with("claude -p --output-format stream-json --verbose"),
        "{}",
        calls[0]
    );
    for c in &calls {
        assert!(!c.contains("--model") && !c.contains("--effort"), "{c}");
    }
    let st = state(&r);
    assert_eq!((st.model, st.effort), (None, None));
    assert!(runner_log(&r).contains("claude: Claude Code's defaults"));
}

#[test]
fn model_and_effort_reach_every_claude_call_and_state() {
    let r = blocked_attempt(
        tempfile::tempdir().unwrap(),
        &plan_with("model = \"opus\"\neffort = \"high\""),
    );
    let calls = claude_calls(&r);
    assert_eq!(calls.len(), 2, "the round and the checkpoint turn");
    for c in &calls {
        assert!(
            c.contains(
                "claude -p --output-format stream-json --verbose --model opus --effort high"
            ),
            "{c}"
        );
    }
    assert!(calls[1].contains("--max-turns"), "{}", calls[1]);
    let st = state(&r);
    assert_eq!(st.model.as_deref(), Some("opus"));
    assert_eq!(st.effort.as_deref(), Some("high"));
    assert!(runner_log(&r).contains("claude: model opus, effort high"));
}

#[test]
fn only_a_model_adds_only_model() {
    let r = blocked_attempt(
        tempfile::tempdir().unwrap(),
        &plan_with("model = \"claude-sonnet-4-5\""),
    );
    for c in claude_calls(&r) {
        assert!(
            c.contains("--model claude-sonnet-4-5") && !c.contains("--effort"),
            "{c}"
        );
    }
}

#[test]
fn resume_keeps_the_model_and_an_edited_plan_changes_it() {
    let first = blocked_attempt(tempfile::tempdir().unwrap(), &plan_with("model = \"opus\""));
    let Run { home, layout, .. } = first;

    // Plain resume: same plan, same model, no change logged.
    resume::prepare(&layout, ID, Request::default(), &|_| false).unwrap();
    assert_eq!(
        folder::read_state(&layout).unwrap().model.as_deref(),
        Some("opus")
    );
    let second = blocked_attempt(home, "");
    for c in claude_calls(&second) {
        assert!(c.contains("--model opus"), "{c}");
    }
    assert!(!runner_log(&second).contains("the plan changed"));

    // `--plan edited.md` with another model and an effort.
    let Run { home, layout, .. } = second;
    let edited = home.path().join("edited.md");
    fs::write(&edited, plan_with("model = \"sonnet\"\neffort = \"low\"")).unwrap();
    let req = Request {
        plan: Some(&edited),
        max_rounds: None,
        ..Request::default()
    };
    resume::prepare(&layout, ID, req, &|_| false).unwrap();
    let third = blocked_attempt(home, "");
    for c in claude_calls(&third) {
        assert!(
            c.contains("--model sonnet --effort low") && !c.contains("opus"),
            "{c}"
        );
    }
    let st = state(&third);
    assert_eq!(
        (st.model.as_deref(), st.effort.as_deref()),
        (Some("sonnet"), Some("low"))
    );
    assert!(
        runner_log(&third)
            .contains("claude: the plan changed model opus to model sonnet, effort low"),
        "{}",
        runner_log(&third)
    );
}
