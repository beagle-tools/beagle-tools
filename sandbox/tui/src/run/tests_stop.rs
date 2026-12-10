//! The graceful stop against the fake podman: the agent's checkpoint
//! turn, the runner's fallback, the WIP push (or why not) and a teardown
//! that always runs.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::time::Duration;

use super::checkpoint;
use super::fake::{
    assert_stopped, result_line, run_opts, write_out, Fake, FakeCred, Opts, Round, Run,
    EXPIRED_STREAM,
};
use super::folder::{self, Layout, State};
use crate::budget::Limits;
use crate::stop::StopReason;

pub(super) const ID: &str = "fix-retry-1a2b";
pub(super) const WIP: &str = "sandbox/fix-retry-1a2b/wip";

pub(super) const AGENT_CHECKPOINT: &str =
    "+++\nsandbox = \"fix-retry-1a2b\"\niteration = 1\n+++\n\n\
## Done\n- Extracted the client.\n\n## In progress\n- Backoff half done.\n\n\
## Blocked by\n- The plan doesn't say the retry cap.\n\n## Next\n1. Ask for the cap.\n\n\
## Learned\n- `cargo test -p widgets-client` is the fast check.\n";

pub(super) fn claude() -> FakeCred {
    Opts::cred("claude", "CLAUDE_CODE_OAUTH_TOKEN", false)
}

pub(super) fn github() -> FakeCred {
    Opts::cred("github", "GH_TOKEN", false)
}

/// A round that ends with `stop.json` saying `reason`.
pub(super) fn stops(reason: &'static str) -> Round {
    Box::new(move |l: &Layout| {
        write_out(
            l,
            "stop.json",
            &format!(r#"{{"reason":"{reason}","summary":"needs a decision"}}"#),
        );
        result_line(0.01)
    })
}

/// The checkpoint turn: the agent writes `text` as its draft.
pub(super) fn turn(text: &'static str) -> Round {
    Box::new(move |l: &Layout| {
        write_out(l, "checkpoint.md", text);
        result_line(0.02)
    })
}

pub(super) fn state(r: &Run) -> State {
    folder::read_state(&r.layout).unwrap()
}

pub(super) fn saved(r: &Run) -> String {
    fs::read_to_string(r.layout.checkpoint()).unwrap()
}

/// The `git …` calls the stop made, joined.
fn git_calls(r: &Run, sub: &str) -> Vec<String> {
    r.fake
        .calls
        .iter()
        .filter_map(|c| {
            c.iter()
                .position(|a| a == "git")
                .map(|at| c[at + 1..].join(" "))
        })
        .filter(|c| c.contains(sub))
        .collect()
}

fn graceful(rounds: Vec<Round>, setup: impl FnOnce(&mut Fake), creds: Vec<FakeCred>) -> Run {
    run_opts(rounds, Limits::default(), setup, Opts::graceful(creds))
}

#[test]
fn the_agent_writes_the_checkpoint_in_a_last_turn_and_the_wip_is_pushed() {
    let r = graceful(
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        |f| f.git.dirty = " M src/client.rs\n".to_owned(),
        vec![claude(), github()],
    );
    assert_stopped(&r, StopReason::AgentBlocked);
    assert_eq!(r.fake.prompts.len(), 2, "one checkpoint turn");
    let ask = &r.fake.prompts[1];
    assert!(
        ask.contains("stopping: agent_blocked") && ask.contains(WIP),
        "{ask}"
    );
    let turn_call = r
        .fake
        .calls
        .iter()
        .rfind(|c| c.contains(&"claude".to_owned()))
        .unwrap();
    assert!(turn_call.join(" ").contains("--max-turns 6"));
    assert_eq!(git_calls(&r, "commit").len(), 1, "the uncommitted work");
    assert!(
        git_calls(&r, "commit")[0].contains("WIP: sandbox fix-retry-1a2b stopped (agent_blocked)")
    );
    assert_eq!(
        git_calls(&r, "push"),
        [format!("push --no-verify origin HEAD:refs/heads/{WIP}")]
    );
    let st = state(&r);
    assert_eq!(st.pushed.as_deref(), Some(WIP));
    assert_eq!(st.checkpoint_by.as_deref(), Some("agent"));
    assert_eq!(
        st.checkpoint.as_deref(),
        Some(r.layout.checkpoint().to_str().unwrap())
    );
    assert!((st.cost_usd - 0.03).abs() < 1e-9, "the turn's spend counts");
    let text = saved(&r);
    checkpoint::validate(&text).unwrap();
    for want in [
        "stop_reason = \"agent_blocked\"",
        &format!("branch = \"{WIP}\""),
        "head = \"1234abc\"",
        "attempt = 1",
        "WIP pushed to",
        "Backoff half done",
    ] {
        assert!(text.contains(want), "{want} in {text}");
    }
    assert_eq!(
        fs::read_to_string(r.layout.checkpoints().join("001.md")).unwrap(),
        text
    );
}

#[test]
fn a_checkpoint_from_the_stopping_round_skips_the_turn() {
    let round: Round = Box::new(|l: &Layout| {
        write_out(l, "checkpoint.md", AGENT_CHECKPOINT);
        write_out(
            l,
            "stop.json",
            r#"{"reason":"agent_blocked","summary":"cap?"}"#,
        );
        result_line(0.01)
    });
    let r = graceful(vec![round], |_| {}, vec![claude(), github()]);
    assert_stopped(&r, StopReason::AgentBlocked);
    assert_eq!(r.fake.prompts.len(), 1);
    assert_eq!(state(&r).checkpoint_by.as_deref(), Some("agent"));
    assert_eq!(
        git_calls(&r, "commit"),
        Vec::<String>::new(),
        "nothing uncommitted"
    );
}

#[test]
fn claude_blocked_auth_gets_the_runners_checkpoint_and_no_push_without_a_token() {
    let stream = format!("{EXPIRED_STREAM}{}", result_line(0.0));
    let r = graceful(
        vec![Box::new(move |_: &Layout| stream.clone())],
        |f| f.git.commits = "1111aaa first step\n".to_owned(),
        vec![claude()],
    );
    assert_stopped(&r, StopReason::BlockedAuth);
    assert_eq!(r.fake.prompts.len(), 1, "Claude can't take a turn");
    assert_eq!(git_calls(&r, "push"), Vec::<String>::new());
    assert_eq!(git_calls(&r, "bundle").len(), 1);
    let st = state(&r);
    assert_eq!(st.checkpoint_by.as_deref(), Some("runner"));
    assert_eq!(st.pushed, None);
    let note = st.push.unwrap();
    assert!(note.contains("Not pushed: no GitHub token"), "{note}");
    assert!(note.contains("out/wip.bundle"), "{note}");
    let text = saved(&r);
    checkpoint::validate(&text).unwrap();
    for want in [
        "stop_reason = \"blocked_auth\"",
        "written_by = \"runner\"",
        "OAuth token has expired",
        "beagle sandbox auth set-claude",
        "1111aaa first step",
        "Claude's credential failed",
    ] {
        assert!(text.contains(want), "{want} in {text}");
    }
}

#[test]
fn github_blocked_auth_from_a_tool_skips_the_push() {
    let r = graceful(
        vec![
            Box::new(|_: &Layout| include_str!("../stream/fixtures/tool_gh_401.jsonl").to_owned()),
            turn(AGENT_CHECKPOINT),
        ],
        |_| {},
        vec![claude(), github()],
    );
    assert_stopped(&r, StopReason::BlockedAuth);
    assert_eq!(
        r.fake.prompts.len(),
        2,
        "Claude still works: it writes the checkpoint"
    );
    assert_eq!(git_calls(&r, "push"), Vec::<String>::new());
    let st = state(&r);
    assert!(st
        .detail
        .unwrap()
        .starts_with("github: HTTP 401: Bad credentials"));
    assert!(st.push.unwrap().contains("GitHub's credential failed"));
    assert_eq!(st.checkpoint_by.as_deref(), Some("agent"));
}

#[test]
fn the_wip_goes_to_the_current_stack_branch() {
    let branch = "sandbox/fix-retry-1a2b/02-backoff";
    let r = graceful(
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        |f| f.git.branch = branch.to_owned(),
        vec![claude(), github()],
    );
    assert_eq!(
        git_calls(&r, "push"),
        [format!("push --no-verify origin HEAD:refs/heads/{branch}")]
    );
    assert!(saved(&r).contains(&format!("branch = \"{branch}\"")));
}

#[test]
fn a_failed_push_is_said_in_the_checkpoint_and_the_log() {
    let r = graceful(
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        |f| f.git.push_code = 128,
        vec![claude(), github()],
    );
    let st = state(&r);
    assert_eq!(st.pushed, None);
    let note = st.push.unwrap();
    assert!(note.contains("failed: exit 128"), "{note}");
    assert!(saved(&r).contains("failed: exit 128"));
    let log = fs::read_to_string(r.layout.runner_log()).unwrap();
    assert!(log.contains("stop: Push to"), "{log}");
}

#[test]
fn a_turn_that_runs_out_of_time_or_writes_nonsense_falls_back() {
    let slow = graceful(
        vec![stops("agent_blocked"), turn(AGENT_CHECKPOINT)],
        |f| f.round_time = Duration::from_mins(5),
        vec![claude(), github()],
    );
    assert_eq!(state(&slow).checkpoint_by.as_deref(), Some("runner"));
    let log = fs::read_to_string(slow.layout.runner_log()).unwrap();
    assert!(log.contains("cut at 180 s"), "{log}");

    let sloppy = graceful(
        vec![stops("agent_blocked"), turn("I'm done, bye")],
        |_| {},
        vec![claude(), github()],
    );
    assert_eq!(state(&sloppy).checkpoint_by.as_deref(), Some("runner"));
    let text = saved(&sloppy);
    assert!(text.contains("the agent's checkpoint is invalid"), "{text}");
    assert!(text.contains("WIP pushed to"), "the push still happens");
}

#[test]
fn a_signal_stops_hard_without_a_turn_but_still_pushes() {
    let r = graceful(
        vec![Box::new(|_: &Layout| result_line(0.01))],
        |f| f.signal_on_call = Some(1),
        vec![claude(), github()],
    );
    assert_stopped(&r, StopReason::Killed);
    assert_eq!(r.fake.prompts.len(), 1);
    assert_eq!(state(&r).checkpoint_by.as_deref(), Some("runner"));
    assert!(saved(&r).contains("stopped hard"));
    assert_eq!(git_calls(&r, "push").len(), 1);
}

#[test]
fn teardown_runs_when_the_container_is_gone_or_the_stop_breaks() {
    let gone = graceful(
        vec![stops("agent_blocked")],
        |f| f.git.broken = true,
        vec![claude(), github()],
    );
    assert_stopped(&gone, StopReason::AgentBlocked);
    assert_eq!(gone.fake.prompts.len(), 1, "no turn into a dead container");
    assert!(state(&gone).push.unwrap().contains("couldn't be read"));
    assert!(saved(&gone).contains("can't be reached"));

    let mut opts = Opts::graceful(vec![claude()]);
    opts.panic = true;
    let broken = run_opts(
        vec![stops("agent_blocked")],
        Limits::default(),
        |_| {},
        opts,
    );
    assert_stopped(&broken, StopReason::AgentBlocked);
    let log = fs::read_to_string(broken.layout.runner_log()).unwrap();
    assert!(log.contains("tearing down anyway"));
}

#[test]
fn done_collects_the_stack_into_state_and_the_checkpoint() {
    let done_with_stack: Round = Box::new(|l: &Layout| {
        let prs: Vec<String> = (1..=3)
            .map(|n| {
                let name = ["01-retry-policy", "02-client-retries", "03-docs"][n - 1];
                format!(
                    r#"{{"name": "{name}", "branch": "sandbox/{ID}/{name}", "number": {}, "url": "https://github.com/acme/widgets/pull/{}"}}"#,
                    100 + n,
                    100 + n
                )
            })
            .collect();
        let stack = format!(
            r#"{{"sandbox": "{ID}", "base": "main", "prs": [{}]}}"#,
            prs.join(",")
        );
        write_out(l, "stack.json", &stack);
        write_out(l, "stop.json", r#"{"reason":"done","summary":"all green"}"#);
        result_line(0.01)
    });
    let r = graceful(
        vec![done_with_stack, turn(AGENT_CHECKPOINT)],
        |_| {},
        vec![claude(), github()],
    );
    assert_stopped(&r, StopReason::Done);
    let numbers: Vec<u64> = state(&r).stack.iter().map(|p| p.number).collect();
    assert_eq!(numbers, [101, 102, 103]);
    assert_eq!(
        state(&r).stack[0].branch,
        format!("sandbox/{ID}/01-retry-policy")
    );
    let text = saved(&r);
    assert!(text.contains("prs = [101, 102, 103]"), "{text}");
    assert!(
        text.contains("https://github.com/acme/widgets/pull/101"),
        "{text}"
    );
    let log = fs::read_to_string(r.layout.runner_log()).unwrap_or_default();
    assert!(log.contains("3 stacked draft PRs"), "{log}");
}
