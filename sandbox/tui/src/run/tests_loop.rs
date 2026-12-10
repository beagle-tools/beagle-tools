//! The runner loop against a fake podman and a fake `claude -p` stream:
//! done, budget, timeout, a hook stop, an auth failure and `stop`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::time::Duration;

use super::fake::{
    assert_stopped, result_line, run, run_with, write_out, Round, EXPIRED_STREAM, OK_STREAM,
};
use super::folder::{self, Layout};
use crate::budget::Limits;
use crate::stop::StopReason;

#[test]
fn a_done_claim_whose_checks_pass_stops_done() {
    let rounds: Vec<Round> = vec![Box::new(|l: &Layout| {
        write_out(
            l,
            "checkpoint.md",
            "+++\niteration = 1\n+++\n## Done\n- all\n",
        );
        write_out(
            l,
            "stop.json",
            r#"{"reason":"done","summary":"tests pass"}"#,
        );
        OK_STREAM.to_owned()
    })];
    let r = run(rounds, Limits::default());
    assert_stopped(&r, StopReason::Done);
    let state = folder::read_state(&r.layout).unwrap();
    assert_eq!(state.round, 1);
    assert!((state.cost_usd - 0.0421).abs() < 1e-9);
    assert!(state
        .detail
        .unwrap()
        .contains("2 Done-when command(s) pass"));
    // Clone, one round, the plan's two Done-when commands; the runner's
    // own `git` reads (progress marks) get no credentials.
    let with_env: Vec<(&Vec<String>, &Vec<String>)> = r
        .fake
        .calls
        .iter()
        .filter(|c| c[0] == "exec")
        .zip(&r.fake.env_names)
        .filter(|(_, names)| !names.is_empty())
        .collect();
    assert_eq!(with_env.len(), 4);
    assert!(with_env[0]
        .0
        .contains(&"https://github.com/acme/widgets.git".to_owned()));
    assert!(with_env[2]
        .0
        .contains(&"cargo test -p widgets-client".to_owned()));
    for (call, names) in with_env {
        assert_eq!(names, &["FAKE_TOKEN"]);
        let at = call.iter().position(|a| a == "FAKE_TOKEN").unwrap();
        assert_eq!(call[at - 1], "--env", "the name only, value in the env");
    }
    let prompt = &r.fake.prompts[0];
    assert!(prompt.contains("round 1 of at most 30"));
    assert!(prompt.contains("## Goal") && prompt.contains("None yet: this is the first round"));
    assert!(r.layout.checkpoint().exists() && r.layout.checkpoints().join("001.md").exists());
    assert_eq!(
        fs::read_to_string(r.layout.round_log(1)).unwrap(),
        OK_STREAM
    );
    let log = fs::read_to_string(r.layout.runner_log()).unwrap();
    assert!(log.contains("tool: Bash") && log.contains("stopped: done (exit 0)"));
}

#[test]
fn a_failed_done_check_goes_back_to_the_agent() {
    let claim = |l: &Layout| {
        write_out(
            l,
            "stop.json",
            r#"{"reason":"done","summary":"I think so"}"#,
        );
        result_line(0.01)
    };
    let rounds: Vec<Round> = vec![Box::new(claim), Box::new(claim)];
    let r = run_with(rounds, Limits::default(), |f| f.checks.push_back(1), false);
    assert_stopped(&r, StopReason::Done);
    assert_eq!(r.fake.prompts.len(), 2);
    assert!(r.fake.prompts[1].contains("`cargo test -p widgets-client` exited 1"));
    assert!(r.fake.prompts[1].contains("test failed"));
}

#[test]
fn spending_the_budget_stops_with_budget() {
    let limits = Limits {
        usd: 0.5,
        ..Limits::default()
    };
    let rounds: Vec<Round> = (0..5)
        .map(|_| Box::new(|_: &Layout| result_line(0.3)) as Round)
        .collect();
    let r = run(rounds, limits);
    assert_stopped(&r, StopReason::Budget);
    assert_eq!(r.fake.prompts.len(), 2, "0.30 + 0.30 reaches $0.50");
}

#[test]
fn the_round_limit_stops_with_budget() {
    let limits = Limits {
        iterations: 1,
        ..Limits::default()
    };
    let r = run(vec![Box::new(|_: &Layout| result_line(0.01))], limits);
    assert_stopped(&r, StopReason::Budget);
    assert!(folder::read_state(&r.layout)
        .unwrap()
        .detail
        .unwrap()
        .contains("1 rounds run"));
}

#[test]
fn the_wall_clock_stops_with_timeout() {
    let limits = Limits {
        wall_clock: Duration::from_mins(90),
        ..Limits::default()
    };
    let rounds: Vec<Round> = (0..5)
        .map(|_| Box::new(|_: &Layout| result_line(0.01)) as Round)
        .collect();
    let r = run_with(
        rounds,
        limits,
        |f| f.round_time = Duration::from_hours(1),
        false,
    );
    assert_stopped(&r, StopReason::Timeout);
    assert_eq!(
        r.fake.prompts.len(),
        2,
        "cut during the second hour-long round"
    );
}

#[test]
fn a_hook_stop_is_critical_even_without_stop_json() {
    let rounds: Vec<Round> = vec![Box::new(|l: &Layout| {
        write_out(
            l,
            "hook.jsonl",
            "{\"time\":1,\"tool\":\"Bash\",\"decision\":\"allow\",\"reason\":\"read\",\"input\":\"ls\"}\n\
             {\"time\":2,\"tool\":\"Bash\",\"decision\":\"stop\",\"reason\":\"aws s3 rb is forbidden\",\"input\":\"aws s3 rb s3://x\"}\n",
        );
        result_line(0.01)
    })];
    let r = run(rounds, Limits::default());
    assert_stopped(&r, StopReason::CriticalCommand);
    let detail = folder::read_state(&r.layout).unwrap().detail.unwrap();
    assert!(detail.contains("aws s3 rb s3://x"), "{detail}");
    assert!(!r.layout.out().join("hook.jsonl").exists());
    let archived = fs::read_to_string(r.layout.logs().join("hook.jsonl")).unwrap();
    assert_eq!(archived.lines().count(), 2);
}

#[test]
fn an_auth_failure_in_the_stream_stops_blocked_auth() {
    let stream = format!("{EXPIRED_STREAM}{}", result_line(0.01));
    let r = run(
        vec![Box::new(move |_: &Layout| stream.clone())],
        Limits::default(),
    );
    assert_stopped(&r, StopReason::BlockedAuth);
    assert_eq!(r.fake.lines_seen, 2, "the round is cut at the auth failure");
    let detail = folder::read_state(&r.layout).unwrap().detail.unwrap();
    assert!(detail.contains("OAuth token has expired"), "{detail}");
}

#[test]
fn a_credential_that_cant_refresh_stops_blocked_auth_before_a_round() {
    let r = run_with(Vec::new(), Limits::default(), |_| {}, true);
    assert_stopped(&r, StopReason::BlockedAuth);
    assert_eq!(r.fake.prompts.len(), 0);
    let detail = folder::read_state(&r.layout).unwrap().detail.unwrap();
    assert_eq!(detail, "fake: the session expired");
}

#[test]
fn stop_cuts_the_round_and_stops_killed() {
    let rounds: Vec<Round> = vec![Box::new(|l: &Layout| {
        fs::write(l.stop_request(), "now").unwrap();
        format!("{}\n{}", OK_STREAM.trim_end(), result_line(0.01))
    })];
    let r = run(rounds, Limits::default());
    assert_stopped(&r, StopReason::Killed);
    assert_eq!(r.fake.lines_seen, 1, "cut after the first line");
}

#[test]
fn an_agent_blocked_stop_json_is_honoured_and_an_unknown_reason_ignored() {
    let rounds: Vec<Round> = vec![
        Box::new(|l: &Layout| {
            write_out(l, "stop.json", r#"{"reason":"budget"}"#);
            result_line(0.01)
        }),
        Box::new(|l: &Layout| {
            write_out(
                l,
                "stop.json",
                r#"{"reason":"agent_blocked","summary":"needs an API change"}"#,
            );
            result_line(0.01)
        }),
    ];
    let r = run(rounds, Limits::default());
    assert_stopped(&r, StopReason::AgentBlocked);
    assert_eq!(r.fake.prompts.len(), 2);
    let log = fs::read_to_string(r.layout.runner_log()).unwrap();
    assert!(log.contains("ignored: out/stop.json has reason `budget`"));
}

#[test]
fn two_rounds_without_a_result_stop_killed() {
    let rounds: Vec<Round> = (0..3)
        .map(|_| Box::new(|_: &Layout| "not json".to_owned()) as Round)
        .collect();
    let r = run(rounds, Limits::default());
    assert_stopped(&r, StopReason::Killed);
    assert_eq!(r.fake.prompts.len(), 2);
}

fn idle() -> Round {
    Box::new(|_: &Layout| result_line(0.01))
}

#[test]
fn rounds_that_change_nothing_stop_with_no_progress() {
    let r = run((0..5).map(|_| idle()).collect(), Limits::default());
    assert_stopped(&r, StopReason::NoProgress);
    assert_eq!(r.fake.prompts.len(), 3, "the default is 3 rounds");
    let detail = folder::read_state(&r.layout).unwrap().detail.unwrap();
    assert!(detail.starts_with("3 rounds in a row"), "{detail}");

    let limits = Limits {
        no_progress: 2,
        ..Limits::default()
    };
    let r = run((0..5).map(|_| idle()).collect(), limits);
    assert_stopped(&r, StopReason::NoProgress);
    assert_eq!(r.fake.prompts.len(), 2);
}

#[test]
fn progress_lines_scout_changes_and_commits_each_count() {
    let limits = Limits {
        iterations: 6,
        ..Limits::default()
    };
    // Alternate: a progress line, a scout file, a new commit.
    let refs = std::rc::Rc::new(std::cell::RefCell::new("aaaa\n".to_owned()));
    let rounds: Vec<Round> = (0..6)
        .map(|n| {
            let refs = std::rc::Rc::clone(&refs);
            Box::new(move |l: &Layout| {
                match n % 3 {
                    0 => {
                        let path = l.out().join("progress.jsonl");
                        let mut text = fs::read_to_string(&path).unwrap_or_default();
                        text.push_str("{\"step\":1}\n");
                        fs::write(path, text).unwrap();
                    }
                    1 => fs::write(l.scout().join(format!("task-{n}.md")), "x").unwrap(),
                    _ => *refs.borrow_mut() = format!("commit{n}\n"),
                }
                result_line(0.01)
            }) as Round
        })
        .collect();
    let r = run_with(rounds, limits, move |f| f.git.refs = refs, false);
    assert_stopped(&r, StopReason::Budget);
    assert_eq!(r.fake.prompts.len(), 6);
}
