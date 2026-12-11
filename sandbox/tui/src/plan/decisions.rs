//! `## Decisions`: the optional plan section where answers given between
//! attempts are recorded (by a crew lead, or the user), one dated line
//! each. The plan is in every round's prompt, so the agent reads them.

use super::check::{Content, Problem};
use super::parse::RawSection;

/// `## Decisions` (optional; may be empty): every line is one dated
/// answer, `- YYYY-MM-DD (who) Q: <question> A: <answer>`, on one line.
pub(super) fn problems(raw: &RawSection<'_>, content: &[Content]) -> Vec<Problem> {
    content
        .iter()
        .filter(|c| !c.in_code && !decision(&c.text))
        .map(|c| {
            Problem::at(
                c.line,
                format!(
                    "## {}: `{}` is not `- YYYY-MM-DD (who) Q: <question> A: <answer>` on one line",
                    raw.heading,
                    c.text.trim()
                ),
            )
        })
        .collect()
}

/// Whether `line` is one dated decision.
pub(super) fn decision(line: &str) -> bool {
    let Some(rest) = line.trim().strip_prefix("- ") else {
        return false;
    };
    let (Some(date), Some(rest)) = (rest.get(..10), rest.get(10..)) else {
        return false;
    };
    let date_ok = date.char_indices().all(|(i, c)| {
        if i == 4 || i == 7 {
            c == '-'
        } else {
            c.is_ascii_digit()
        }
    });
    let Some(rest) = rest.strip_prefix(" (") else {
        return false;
    };
    let Some((who, rest)) = rest.split_once(") ") else {
        return false;
    };
    let Some(rest) = rest.strip_prefix("Q: ") else {
        return false;
    };
    let Some((q, a)) = rest.split_once(" A: ") else {
        return false;
    };
    date_ok && !who.trim().is_empty() && !q.trim().is_empty() && !a.trim().is_empty()
}
