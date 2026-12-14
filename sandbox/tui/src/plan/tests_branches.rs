//! Tests for how a plan's work looks on GitHub: `branch_prefix`,
//! `-> branch` on a `## PRs` line, and `author`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;

/// The filled example plan that ships with the tool.
const EXAMPLE: &str = include_str!("../../../examples/plan.md");

fn messages(text: &str) -> Vec<String> {
    check(text).iter().map(ToString::to_string).collect()
}

fn with(line: &str) -> String {
    EXAMPLE.replacen("+++\n", &format!("+++\n{line}\n"), 1)
}

fn on_first_pr(suffix: &str) -> String {
    EXAMPLE.replace("unit-tested\n", &format!("unit-tested {suffix}\n"))
}

#[test]
fn named_branches_and_an_author_pass() {
    for ok in [
        with("branch_prefix = \"feature/retry\""),
        with("author = \"Pat Doe <pat@example.com>\""),
        on_first_pr("-> branch fix/retry-policy"),
    ] {
        assert_eq!(messages(&ok), Vec::<String>::new(), "{ok}");
    }
}

#[test]
fn bad_branches_and_authors_are_refused() {
    for (text, says) in [
        (
            with("branch_prefix = 3"),
            "`branch_prefix` must be a string",
        ),
        (with("branch_prefix = \"main\""), "branch_prefix"),
        (with("author = \"Pat Doe\""), "`author` must be"),
        (on_first_pr("-> branch main"), "main branch"),
        (on_first_pr("-> branch x;y"), "plain branch"),
        (
            EXAMPLE
                .replace("its defaults\n", "its defaults -> branch sandbox/a/01\n")
                .replace("unit-tested\n", "unit-tested -> branch sandbox/a/01\n"),
            "two PRs",
        ),
    ] {
        let got = messages(&text);
        assert!(got.iter().any(|m| m.contains(says)), "{says}: {got:?}");
    }
}
