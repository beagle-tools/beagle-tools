//! The approval `beagle crew rules apply` needs: the user's own answer to
//! a block of the caller's project, typed with its code in the manager
//! chat and relayed by crew (`relay/ledger.rs`, outcome `sent`), at most
//! [`MAX_AGE`] old, saying yes.
//!
//! ```text
//! ledger lines with the code ─▶ sent (a block, not a permission prompt)
//!   ─▶ the caller's project ─▶ within 7 days ─▶ the answer approves
//! ```

use crate::relay::ledger::{Entry, Outcome};

/// How long a relayed approval counts, in seconds (7 days).
pub const MAX_AGE: i64 = 7 * 86_400;

/// The newest ledger line with `code` that approves a change for
/// `project` at `now`, or one line saying why none does (never the
/// answer's words).
pub fn approval<'a>(
    entries: &'a [Entry],
    code: &str,
    project: &str,
    now: i64,
) -> Result<&'a Entry, String> {
    let with: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.code.as_deref() == Some(code))
        .collect();
    if with.is_empty() {
        return Err(format!(
            "--approved {code}: no answer with that code in the relay ledger; the user \
             approves by answering the block's code in the manager chat"
        ));
    }
    let sent: Vec<&Entry> = with
        .into_iter()
        .filter(|e| e.outcome == Outcome::Sent && !e.dialog)
        .collect();
    if sent.is_empty() {
        return Err(format!(
            "--approved {code}: no answer with that code was relayed to a lead's block \
             (`beagle crew relay check {code}` says why)"
        ));
    }
    let ours: Vec<&Entry> = sent
        .into_iter()
        .filter(|e| e.project.as_deref() == Some(project))
        .collect();
    if ours.is_empty() {
        return Err(format!(
            "--approved {code}: that answer was to another project's block, not {project}'s"
        ));
    }
    let fresh: Vec<&Entry> = ours
        .into_iter()
        .filter(|e| e.unix > 0 && now - e.unix <= MAX_AGE)
        .collect();
    if fresh.is_empty() {
        return Err(format!(
            "--approved {code}: that answer was relayed more than 7 days ago; block and ask \
             the user again"
        ));
    }
    fresh
        .into_iter()
        .rev()
        .find(|e| approves(e.answer.as_deref().unwrap_or_default()))
        .ok_or_else(|| {
            format!(
                "--approved {code}: the user's answer doesn't approve it (it must start with \
                 \"yes\" or say \"approve\")"
            )
        })
}

/// Whether `answer` says yes: its first word is `yes`, or one of its
/// clauses (split at `,` `;` `:` `.` `!` `?` and line breaks) says
/// `approve`/`approved`/`approves` with no `not`, `don't`, `never`,
/// `cannot`, `can't` or `won't` in that clause. So "approve both drafts,
/// leads never deploy" approves and "I don't approve" doesn't. An answer
/// whose first word says no (`no`, `nope`, `don't`, `dont`, `never`,
/// `not`) never approves, whatever follows: "k3f7 no, approve the other
/// one" is a no to k3f7. The first word is the first that says something
/// (`NEUTRAL` skipped), so "ok yes to all" and "all yes" approve and
/// "ok no" doesn't. Case-insensitive.
pub fn approves(answer: &str) -> bool {
    let said = words(answer);
    let first = said.iter().find(|w| !NEUTRAL.contains(&w.as_str()));
    match first.map(String::as_str) {
        Some("yes") => return true,
        Some("no" | "nope" | "don't" | "dont" | "never" | "not") => return false,
        _ => {}
    }
    answer
        .split([',', ';', ':', '.', '!', '?', '\n'])
        .map(words)
        .any(|clause| {
            let approve = clause
                .iter()
                .any(|w| matches!(w.as_str(), "approve" | "approved" | "approves"));
            let negated = clause.iter().any(|w| {
                matches!(
                    w.as_str(),
                    "not" | "don't" | "dont" | "never" | "cannot" | "can't" | "won't"
                )
            });
            approve && !negated
        })
}

/// Leading words that say neither yes nor no, skipped when looking for
/// an answer's first word: the ones relay drops (`ok`, `please`, `just`)
/// and those naming every block (`all of them yes`).
const NEUTRAL: &[&str] = &[
    "ok",
    "okay",
    "sure",
    "please",
    "just",
    "all",
    "both",
    "everything",
    "of",
    "them",
    "the",
    "rest",
];

/// The lowercase words of `text`, with a curly apostrophe made straight.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('\u{2019}', "'"))
        .collect()
}
