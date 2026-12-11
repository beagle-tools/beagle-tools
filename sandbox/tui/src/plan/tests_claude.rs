//! Tests for the plan's `model` and `effort`: optional, validated, and
//! turned into `claude -p` flags.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;

/// The filled example plan that ships with the tool.
const EXAMPLE: &str = include_str!("../../../examples/plan.md");

fn messages(text: &str) -> Vec<String> {
    check(text).iter().map(ToString::to_string).collect()
}

#[test]
fn model_and_effort_are_optional_and_read_from_the_frontmatter() {
    let with = |line: &str| EXAMPLE.replacen("+++\n", &format!("+++\n{line}\n"), 1);
    assert_eq!(claude(EXAMPLE), Claude::default());
    assert_eq!(claude(EXAMPLE).args(), Vec::<String>::new());
    for ok in [
        "model = \"opus\"",
        "model = \"claude-opus-5-5\"",
        "model = \"claude-sonnet-4-5[1m]\"",
        "model = \"us.anthropic.claude-sonnet-4-5-v1:0\"",
        "effort = \"xhigh\"",
        "model = \"sonnet\"\neffort = \"low\"",
    ] {
        assert_eq!(messages(&with(ok)), Vec::<String>::new(), "{ok}");
    }
    let both = claude(&with("model = \"opus\"\neffort = \"max\""));
    assert_eq!(both.model.as_deref(), Some("opus"));
    assert_eq!(both.effort.as_deref(), Some("max"));
    assert_eq!(both.args(), ["--model", "opus", "--effort", "max"]);
    assert_eq!(both.describe(), "model opus, effort max");
    assert_eq!(
        claude(&with("effort = \"low\"")).args(),
        ["--effort", "low"]
    );
}

#[test]
fn bad_model_or_effort_fails_the_check() {
    let with = |line: &str| EXAMPLE.replacen("+++\n", &format!("+++\n{line}\n"), 1);
    for (bad, want) in [
        ("model = \"\"", "`model` is empty"),
        ("model = \"  \"", "`model` is empty"),
        ("model = 4", "`model` must be a string"),
        (
            "model = \"--dangerously-skip-permissions\"",
            "isn't a model id or alias",
        ),
        ("model = \"opus; rm -rf /\"", "isn't a model id or alias"),
        ("model = \"opus high\"", "isn't a model id or alias"),
        (
            "effort = \"extreme\"",
            "`effort`: unknown `extreme`; use one of low, medium, high, xhigh, max",
        ),
        ("effort = 3", "`effort` must be a string"),
    ] {
        let got = messages(&with(bad));
        assert_eq!(got.len(), 1, "{bad}: {got:?}");
        assert!(
            got[0].starts_with("line 1: frontmatter: ") && got[0].contains(want),
            "{bad}: {got:?}"
        );
        assert_eq!(
            claude(&with(bad)),
            Claude::default(),
            "{bad}: ignored when malformed"
        );
    }
    let long = format!("model = \"{}\"", "a".repeat(201));
    assert_eq!(messages(&with(&long)).len(), 1);
}
