//! Tests for `links` (moved from rca with `extract_urls`).
#![allow(clippy::unwrap_used)] // panicking is the correct failure mode in tests
use super::*;

#[test]
fn urls_are_found_trimmed_and_deduplicated() {
    let text = "\
See <https://grafana.example.com/d/abc?from=now-1h> and the Sentry issue
(https://sentry.io/org/proj/issues/42). Also https://sentry.io/org/proj/issues/42,
plus `https://github.com/org/repo/pull/7` — but not http:/broken.";
    let urls = extract_urls(text);
    assert_eq!(
        urls,
        [
            "https://grafana.example.com/d/abc?from=now-1h",
            "https://sentry.io/org/proj/issues/42",
            "https://github.com/org/repo/pull/7",
        ]
    );
}

#[test]
fn bare_scheme_and_empty_text_yield_nothing() {
    assert_eq!(extract_urls(""), [] as [String; 0]);
    assert_eq!(
        extract_urls("https:// is not a url; httpx://nope"),
        [] as [String; 0]
    );
}

#[test]
fn a_spawnable_opener_succeeds() {
    assert!(open_with("true", "https://example.com").is_ok());
}

#[test]
fn a_missing_opener_is_an_error_naming_it() {
    let err = open_with("definitely-not-a-real-opener", "https://example.com").unwrap_err();
    assert_eq!(err.tool, "definitely-not-a-real-opener");
    assert!(err.message.contains("No such file"), "{}", err.message);
}
