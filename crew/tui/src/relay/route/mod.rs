//! Which open blocks a prompt typed in the manager chat answers, and with
//! which words: crew's own rules, never a model (`crew/docs/design.md`,
//! "Relay").
//!
//! ```text
//! prompt ──▶ a code-shaped word that is an open block's or prompt's code?
//!   yes ──▶ codes (`codes.rs`): one leading code: the message less the code;
//!           else parts split at sentence ends, , ; and line breaks: each
//!           code its own part's words, when that part has no `?` and an
//!           answer word ("k3f7 yes z7t2 no": each code the words up to
//!           the next, `spaced.rs`); open codes that none of that reaches
//!           ──▶ the manager hears which and why (never silent)
//!   no  ──▶ no `?` and answer-shaped, part by part (`plain.rs`): "yes",
//!           "yes to 17", "17 yes", "no to the merge", "yes to all of it",
//!           "yes all", "all yes", "just yes to all"?
//!             ──▶ each named thing is exactly one block in view, or "all"
//!           not, but one block in view and it starts with an answer word
//!             ──▶ the whole message answers that block
//!           else a sentence (or a clause of one) without `?` that names
//!           its targets (`sentences.rs`): "… My answer is yes to both.",
//!           "I can't copy codes, so please just yes to all."
//!             ──▶ each block it names gets that sentence
//!           else ──▶ chat (nothing relayed)
//! ```
//!
//! Whether the user really typed the prompt is not decided here: the
//! hook's ledger line and the watcher's transcript check (`send.rs`) prove
//! that for every target alike. Permission prompts are reached only by
//! their code.

mod codes;
mod matching;
mod plain;
mod sentences;
mod spaced;

use std::ops::Range;

use super::OpenBlock;
use crate::names;

/// One open block, as the user may name it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// Its code.
    pub code: String,
    /// The scout project (`gadgets-api`).
    pub project: String,
    /// The task id (`17-per-repo-pr-playbook`).
    pub task: String,
    /// The question it asks (scout's block reason), empty when unknown.
    pub question: String,
    /// The task's title, empty when unknown.
    pub title: String,
}

/// Where one prompt goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Routing {
    /// `(code, answer)` for each block or permission prompt the prompt
    /// answers, in the order named. Empty when `problem` is set.
    pub targets: Vec<(String, String)>,
    /// Code-shaped words that are no open block's or permission prompt's
    /// code.
    pub unknown: Vec<String>,
    /// Why nothing was relayed although the prompt reads like an answer
    /// (a part ambiguous, unmatched or conflicting) or names open codes it
    /// doesn't answer, with the candidates or codes, for the manager to
    /// ask the user.
    pub problem: Option<String>,
}

/// Routes `prompt`. `blocks`: every open block; `dialogs`: the codes of
/// the open permission prompts; `in_view`: the codes of the blocks the
/// user was last shown ([`in_view`]), the only ones a codeless answer
/// reaches.
pub fn route(prompt: &str, blocks: &[Named], dialogs: &[String], in_view: &[String]) -> Routing {
    let shaped = codes_in(prompt);
    if !shaped.is_empty() {
        let known: Vec<&str> = blocks
            .iter()
            .map(|b| b.code.as_str())
            .chain(dialogs.iter().map(String::as_str))
            .collect();
        return codes::route(prompt, &shaped, &known);
    }
    let view: Vec<&Named> = blocks
        .iter()
        .filter(|b| in_view.contains(&b.code))
        .collect();
    plain::route(prompt, blocks, &view)
}

/// The codes of the blocks in view: those whose code appears in `reply`
/// (the manager's words since the user's last prompt), or every block
/// when it shows none.
pub fn in_view(reply: &str, blocks: &[OpenBlock]) -> Vec<String> {
    let shown = codes_in(reply);
    let named: Vec<String> = blocks
        .iter()
        .filter(|b| shown.contains(&b.code))
        .map(|b| b.code.clone())
        .collect();
    if named.is_empty() {
        blocks.iter().map(|b| b.code.clone()).collect()
    } else {
        named
    }
}

/// Whether `prompt` can only be chat, so the hook needs no block list: a
/// `?`, no code-shaped word, and no answer word in a sentence without a
/// `?`.
pub fn plainly_chat(prompt: &str) -> bool {
    prompt.contains('?') && codes_in(prompt).is_empty() && !sentences::may_answer(prompt)
}

/// The distinct code-shaped words of `text`, lowercase, in order.
pub(super) fn codes_in(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for t in tokens(text, 0..text.len()) {
        if let Some(c) = t.code() {
            if !found.contains(&c) {
                found.push(c);
            }
        }
    }
    found
}

/// One whitespace-separated word of a prompt.
#[derive(Debug, Clone)]
pub(super) struct Tok {
    /// Its byte range in the prompt.
    pub span: Range<usize>,
    /// Lowercase, with surrounding punctuation trimmed (a leading `#` and
    /// any `&` kept, a curly apostrophe made straight).
    pub core: String,
}

impl Tok {
    /// Its code, when it has a code's shape (`k3f7`, `#k3f7`, `K3F7:`).
    pub fn code(&self) -> Option<String> {
        let c = self.core.trim_start_matches('#');
        super::code_shaped(c).then(|| c.to_owned())
    }
}

/// The words of `text[range]`, with their spans in `text`.
pub(super) fn tokens(text: &str, range: Range<usize>) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut start = None;
    let slice = &text[range.clone()];
    for (i, ch) in slice.char_indices().chain([(slice.len(), ' ')]) {
        match (ch.is_whitespace(), start) {
            (true, Some(s)) => {
                let span = range.start + s..range.start + i;
                out.push(Tok {
                    core: core(&text[span.clone()]),
                    span,
                });
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    out
}

fn core(word: &str) -> String {
    word.replace('\u{2019}', "'")
        .trim_start_matches(|c: char| !(c.is_alphanumeric() || c == '#' || c == '&'))
        .trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '&'))
        .to_lowercase()
}

/// The parts of `text`: byte ranges split at `,` `;` and line breaks.
pub(super) fn parts(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if matches!(ch, ',' | ';' | '\n') {
            out.push(start..i);
            start = i + ch.len_utf8();
        }
    }
    out.push(start..text.len());
    out
}

/// The parts code mode reads: the sentences of `text` (`sentences.rs`:
/// at `.` `!` `?` before a space or the end, and line breaks), each split
/// again at `,` and `;`.
pub(super) fn clauses(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for s in sentences::sentences(text) {
        let mut start = s.start;
        for (i, ch) in text[s.clone()].char_indices() {
            if matches!(ch, ',' | ';') {
                out.push(start..s.start + i);
                start = s.start + i + ch.len_utf8();
            }
        }
        out.push(start..s.end);
    }
    out
}

/// `text` tidied after words were cut out of it: each run of spaces one
/// space (a line break when it had one), no space before punctuation,
/// and no punctuation or `and` left at either end.
pub(super) fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut gap: Option<char> = None;
    for ch in text.chars() {
        if ch.is_whitespace() {
            gap = Some(if ch == '\n' || gap == Some('\n') {
                '\n'
            } else {
                ' '
            });
            continue;
        }
        if let Some(g) = gap.take() {
            if !out.is_empty() && !matches!(ch, ',' | ';' | ':' | '.' | '!' | '?') {
                out.push(g);
            }
        }
        out.push(ch);
    }
    let mut s = out.as_str();
    loop {
        let before = s;
        s = s.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-'));
        for conj in ["and ", "& "] {
            if s.get(..conj.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(conj))
            {
                s = &s[conj.len()..];
            }
        }
        if s == before {
            return s.to_owned();
        }
    }
}

/// `k3f7 (alpha 03-add-retry: "merge PR #12?")` for the manager.
pub(super) fn describe(b: &Named) -> String {
    let asks = if b.question.is_empty() {
        &b.title
    } else {
        &b.question
    };
    if asks.is_empty() {
        format!("{} ({} {})", b.code, b.project, b.task)
    } else {
        format!(
            "{} ({} {}: \"{}\")",
            b.code,
            b.project,
            b.task,
            names::clean(asks, 120)
        )
    }
}
