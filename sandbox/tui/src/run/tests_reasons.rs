//! Each stop reason through the graceful stop, and the WIP push against
//! the policy hook.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::time::Duration;

use super::checkpoint;
use super::fake::{assert_stopped, result_line, run_opts, write_out, Opts, Round};
use super::folder::Layout;
use super::tests_stop::{claude, github, saved, state, stops, turn, AGENT_CHECKPOINT, ID, WIP};
use super::wip;
use crate::budget::Limits;
use crate::stop::StopReason;

#[test]
fn the_push_passes_the_policy_hook_and_never_targets_the_base() {
    use beagle_sandbox_policy::{classify_command, Context, Outcome};
    let ctx = Context {
        sandbox_id: Some(ID.to_owned()),
        plan_branches: vec!["fix/retry".to_owned()],
        base: Some("main".to_owned()),
        ..Context::default()
    };
    let named = ["fix/retry".to_owned()];
    for current in [
        Some("main"),
        None,
        Some("sandbox/other-0000/01-x"),
        Some("sandbox/fix-retry-1a2b/01-a"),
        Some("fix/retry"),
        Some("fix/other"),
    ] {
        let branch = wip::branch_for(ID, current, "main", &named);
        assert_ne!(branch, "main");
        let cmd = format!("git {}", wip::push_args(&branch).join(" "));
        assert_eq!(
            classify_command(&cmd, &ctx).outcome,
            Outcome::Allow,
            "{cmd}"
        );
    }
    assert_eq!(
        wip::branch_for(ID, Some(&format!("sandbox/{ID}/")), "main", &named),
        WIP
    );
    assert_eq!(
        wip::branch_for(ID, Some("fix/retry"), "main", &named),
        "fix/retry"
    );
    assert_eq!(wip::branch_for(ID, Some("fix/other"), "main", &named), WIP);
}

#[test]
fn every_reason_ends_with_a_valid_checkpoint() {
    let hook_stop: Round = Box::new(|l: &Layout| {
        write_out(
            l,
            "hook.jsonl",
            "{\"decision\":\"stop\",\"reason\":\"forbidden\",\"input\":\"gh pr merge 1\"}\n",
        );
        result_line(0.01)
    });
    let cases: Vec<(StopReason, Vec<Round>, Limits)> = vec![
        (
            StopReason::Done,
            vec![stops("done"), turn(AGENT_CHECKPOINT)],
            Limits::default(),
        ),
        (
            StopReason::CriticalCommand,
            vec![hook_stop, turn(AGENT_CHECKPOINT)],
            Limits::default(),
        ),
        (
            StopReason::Budget,
            vec![
                Box::new(|_: &Layout| result_line(0.01)),
                turn(AGENT_CHECKPOINT),
            ],
            Limits {
                iterations: 1,
                ..Limits::default()
            },
        ),
        (
            StopReason::NoProgress,
            (0..3)
                .map(|_| Box::new(|_: &Layout| result_line(0.01)) as Round)
                .chain([turn(AGENT_CHECKPOINT)])
                .collect(),
            Limits::default(),
        ),
        (
            StopReason::Timeout,
            vec![
                Box::new(|_: &Layout| result_line(0.01)),
                turn(AGENT_CHECKPOINT),
            ],
            Limits {
                wall_clock: Duration::from_secs(30),
                ..Limits::default()
            },
        ),
    ];
    for (reason, rounds, limits) in cases {
        let r = run_opts(
            rounds,
            limits,
            |_| {},
            Opts::graceful(vec![claude(), github()]),
        );
        assert_stopped(&r, reason);
        let text = saved(&r);
        checkpoint::validate(&text).unwrap();
        assert!(
            text.contains(&format!("stop_reason = \"{reason}\"")),
            "{reason}: {text}"
        );
        assert_eq!(
            state(&r).checkpoint_by.as_deref(),
            Some("agent"),
            "{reason}"
        );
        assert_eq!(state(&r).pushed.as_deref(), Some(WIP), "{reason}");
    }
}
