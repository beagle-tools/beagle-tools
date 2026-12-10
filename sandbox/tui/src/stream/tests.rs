//! `parse_line` against recorded-shape stream-json fixtures.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::{parse_line, Event, Usage};

const OK: &str = include_str!("fixtures/ok.jsonl");
const AUTH_INVALID: &str = include_str!("fixtures/auth_invalid.jsonl");
const AUTH_EXPIRED: &str = include_str!("fixtures/auth_expired.jsonl");
const NOT_LOGGED_IN: &str = include_str!("fixtures/not_logged_in.jsonl");
const SYSTEM_401: &str = include_str!("fixtures/system_401.jsonl");
const RATE_LIMIT: &str = include_str!("fixtures/rate_limit.jsonl");

fn events(stream: &str) -> Vec<Event> {
    stream.lines().map(parse_line).collect()
}

fn auth_failures(stream: &str) -> Vec<String> {
    events(stream)
        .into_iter()
        .filter_map(|e| match e {
            Event::AuthFailed(why) => Some(why),
            _ => None,
        })
        .collect()
}

#[test]
fn a_normal_iteration_ends_in_one_result() {
    let events = events(OK);
    let results: Vec<&Event> = events
        .iter()
        .filter(|e| matches!(e, Event::Result(_)))
        .collect();
    assert_eq!(
        results,
        [&Event::Result(Usage {
            turns: 7,
            cost_usd: 0.0421,
            is_error: false
        })]
    );
}

#[test]
fn what_the_agent_says_about_401s_is_not_an_auth_failure() {
    // ok.jsonl's assistant text and tool output both mention 401, an
    // invalid API key and /login: work talk, not Claude's own error.
    assert_eq!(auth_failures(OK), Vec::<String>::new());
}

#[test]
fn an_invalid_token_is_an_auth_failure() {
    let found = auth_failures(AUTH_INVALID);
    assert_eq!(
        found.len(),
        2,
        "the assistant error and the result: {found:?}"
    );
    assert!(found[0].starts_with("Failed to authenticate"), "{found:?}");
}

#[test]
fn an_expired_token_is_an_auth_failure() {
    assert_eq!(
        auth_failures(AUTH_EXPIRED),
        ["OAuth token has expired. Please obtain a new token or refresh your existing token."]
    );
}

#[test]
fn no_login_at_all_is_an_auth_failure() {
    assert_eq!(
        auth_failures(NOT_LOGGED_IN),
        ["Not logged in · Please run /login"]
    );
}

#[test]
fn a_401_retry_is_an_auth_failure() {
    assert_eq!(auth_failures(SYSTEM_401), ["authentication_failed"]);
}

#[test]
fn a_rate_limit_is_not_an_auth_failure() {
    let events = events(RATE_LIMIT);
    assert!(!events.iter().any(|e| matches!(e, Event::AuthFailed(_))));
    assert!(matches!(
        events.last(),
        Some(Event::Result(Usage { is_error: true, .. }))
    ));
}

#[test]
fn junk_lines_are_other() {
    for line in [
        "",
        "not json",
        "[1,2]",
        "{\"type\":42}",
        "{\"no_type\":true}",
    ] {
        assert_eq!(parse_line(line), Event::Other, "{line}");
    }
}

#[test]
fn a_result_without_numbers_counts_zero() {
    assert_eq!(
        parse_line(r#"{"type":"result","total_cost_usd":-3,"num_turns":"x"}"#),
        Event::Result(Usage::default())
    );
}
