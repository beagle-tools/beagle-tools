//! `Limits::parse` and the `Tracker` against a fake stream.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::time::Duration;

use super::{Limits, Tracker, DEFAULT_ITERATIONS, DEFAULT_USD, DEFAULT_WALL_CLOCK};
use crate::stop::StopReason;
use crate::stream::Event;

const HOUR: Duration = Duration::from_hours(1);

/// One fake iteration's stream-json: some chatter, then the result line.
fn iteration(turns: u64, cost: f64) -> String {
    format!(
        "{{\"type\":\"system\",\"subtype\":\"init\"}}\n\
         {{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"working\"}}]}}}}\n\
         {{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":{turns},\"total_cost_usd\":{cost}}}\n"
    )
}

fn limits(budget: &str) -> Limits {
    Limits::parse(budget).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn reads_the_example_plans_budget() {
    let l = limits("2h wall clock, 15 iterations, $10, the default memory and CPUs");
    assert_eq!(l.wall_clock, 2 * HOUR);
    assert_eq!(l.iterations, 15);
    assert!(close(l.usd, 10.0));
    assert_eq!((l.memory, l.cpus), (None, None));
}

#[test]
fn reads_the_templates_example_and_other_spellings() {
    let l = limits("4h, 30 iterations, $20, 4g memory, 4 CPUs (the defaults)");
    assert_eq!(l.memory.as_deref(), Some("4g"));
    assert_eq!(l.cpus, Some(4));
    let l = limits("- 1h30m\n- 5 rounds\n- 2.50 usd");
    assert_eq!(l.wall_clock, Duration::from_mins(90));
    assert_eq!(l.iterations, 5);
    assert!(close(l.usd, 2.5));
    assert!(close(limits("$0.10").usd, 0.10));
}

#[test]
fn defaults_fill_what_is_left_out() {
    let l = limits("defaults");
    assert_eq!(l, Limits::default());
    assert_eq!(l.wall_clock, DEFAULT_WALL_CLOCK);
    assert_eq!(l.iterations, DEFAULT_ITERATIONS);
    assert!(close(l.usd, DEFAULT_USD));
}

#[test]
fn refuses_what_it_cannot_read() {
    for bad in [
        "forever",
        "$0",
        "0 iterations",
        "0h",
        "2h of thinking",
        "lots of iterations",
    ] {
        assert!(Limits::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_ten_cent_budget_stops_with_budget() {
    let mut t = Tracker::new(limits("$0.10"));
    t.observe_all(&iteration(4, 0.06));
    assert_eq!(t.check(Duration::from_secs(60)), None);
    t.observe_all(&iteration(3, 0.05));
    assert_eq!(t.check(Duration::from_secs(120)), Some(StopReason::Budget));
    assert_eq!((t.iterations, t.turns), (2, 7));
    assert!(close(t.cost_usd, 0.11));
    assert!(close(t.usd_left(), 0.0));
}

#[test]
fn the_iteration_limit_stops_with_budget() {
    let mut t = Tracker::new(limits("3 iterations"));
    for n in 1..=3 {
        assert_eq!(t.check(HOUR), None, "before iteration {n}");
        t.observe_all(&iteration(1, 0.0));
    }
    assert_eq!(t.check(HOUR), Some(StopReason::Budget));
}

#[test]
fn the_wall_clock_stops_with_timeout() {
    let mut t = Tracker::new(limits("90m"));
    t.observe_all(&iteration(2, 0.5));
    assert_eq!(t.check(Duration::from_mins(89)), None);
    assert_eq!(t.check(Duration::from_mins(90)), Some(StopReason::Timeout));
}

#[test]
fn spend_wins_over_time_and_auth_over_both() {
    let mut t = Tracker::new(limits("1h, $1"));
    t.observe_all(&iteration(1, 2.0));
    assert_eq!(t.check(2 * HOUR), Some(StopReason::Budget));
    let failed =
        t.observe(r#"{"type":"result","is_error":true,"result":"OAuth token has expired."}"#);
    assert!(matches!(failed, Event::AuthFailed(_)));
    assert_eq!(t.check(2 * HOUR), Some(StopReason::BlockedAuth));
    assert_eq!(t.auth_failure.as_deref(), Some("OAuth token has expired."));
}

#[test]
fn a_resume_continues_the_count() {
    let mut t = Tracker::resume(limits("10 iterations, $5"), 9, 40, 4.0);
    assert_eq!(t.check(HOUR), None);
    t.observe_all(&iteration(2, 0.1));
    assert_eq!(t.check(HOUR), Some(StopReason::Budget));
    assert_eq!((t.iterations, t.turns), (10, 42));
}

#[test]
fn reads_the_no_progress_limit() {
    assert_eq!(Limits::default().no_progress, super::DEFAULT_NO_PROGRESS);
    let l = limits("2h, 15 iterations, 5 rounds without progress");
    assert_eq!((l.iterations, l.no_progress), (15, 5));
    assert_eq!(limits("no progress for 2 rounds").no_progress, 2);
    assert!(Limits::parse("0 rounds without progress").is_err());
    assert!(Limits::parse("no progress").is_err());
}

#[test]
fn a_tool_auth_failure_is_recorded_with_its_service() {
    let mut t = Tracker::new(Limits::default());
    t.observe_all(include_str!("../stream/fixtures/tool_gh_401.jsonl"));
    assert_eq!(t.auth_service, Some(crate::stream::Service::Github));
    assert!(t.auth_failure.unwrap().contains("Bad credentials"));
}
