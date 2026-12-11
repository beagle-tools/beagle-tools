//! `## Decisions`: optional, one dated answer per line.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;

const EXAMPLE: &str = include_str!("../../../examples/plan.md");

fn with_decisions(body: &str) -> String {
    format!("{}\n## Decisions\n\n{body}\n", EXAMPLE.trim_end())
}

fn messages(text: &str) -> Vec<String> {
    check(text).iter().map(ToString::to_string).collect()
}

#[test]
fn dated_answers_pass_and_the_section_is_optional() {
    assert_eq!(messages(EXAMPLE), Vec::<String>::new());
    let text = with_decisions(
        "- 2026-12-11 (lead) Q: retry on 429 as well as 503? A: yes, same backoff.\n\
         - 2026-12-12 (user, in lead pane) Q: may the PR change the public API? A: no.",
    );
    assert_eq!(messages(&text), Vec::<String>::new());
    assert_eq!(messages(&with_decisions("")), Vec::<String>::new());
    assert!(section(&text, "Decisions").is_some());
}

#[test]
fn an_undated_or_half_answer_is_refused_with_its_line() {
    for bad in [
        "- retry on 429? yes",
        "- 2026-12-11 Q: retry? A: yes",
        "- 2026-12-11 (lead) Q: retry on 429?",
        "- 2026-12-11 (lead) Q:  A: yes",
        "- 12/11/2026 (lead) Q: retry? A: yes",
        "- 2026-12-1é (lead) Q: retry? A: yes",
    ] {
        let found = messages(&with_decisions(bad));
        assert_eq!(found.len(), 1, "{bad}: {found:?}");
        assert!(
            found[0].contains("## Decisions:") && found[0].contains("is not `- YYYY-MM-DD"),
            "{found:?}"
        );
        assert!(found[0].starts_with("line "), "{found:?}");
    }
}

#[test]
fn a_second_decisions_section_is_refused() {
    let text = format!(
        "{}\n## Decisions\n\n- 2026-12-12 (lead) Q: a? A: b.\n",
        with_decisions("- 2026-12-11 (lead) Q: a? A: b.")
    );
    let found = messages(&text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("## Decisions: appears again"),
        "{found:?}"
    );
}
