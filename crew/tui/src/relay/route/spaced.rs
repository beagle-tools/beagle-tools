//! One part of a coded answer with words between its codes and no
//! commas, typed where copying is hard: `k4z7 yes d2u8 no`.
//!
//! ```text
//! part ──▶ runs of codes (codes next to each other, or joined by and/&)
//!   starts with a run ──▶ each run takes the words after it, up to the
//!                         next run:  k4z7 yes d2u8 no      → yes | no
//!                                    k4z7 d2u8 yes y7v6 no → yes, yes | no
//!   ends with a run   ──▶ each run takes the words before it, back to
//!                         the run before:  yes to k4z7 no to d2u8 → yes | no
//!   else, or a run with no words of its own ──▶ not split (unclear)
//! ```

use std::ops::Range;

use super::codes::JOINERS;
use super::{tokens, Tok};

/// A run of codes: its first and last word, and its codes.
struct Run {
    first: usize,
    last: usize,
    codes: Vec<String>,
}

/// `prompt[span]` split into one sub-part per run of codes, each with
/// its codes; `None` when it doesn't split by the rules above.
pub(super) fn split(prompt: &str, span: Range<usize>) -> Option<Vec<(Range<usize>, Vec<String>)>> {
    let toks = tokens(prompt, span.clone());
    let runs = runs(&toks);
    if runs.len() < 2 {
        return None;
    }
    let says = |words: &[Tok]| {
        words
            .iter()
            .any(|t| !t.core.is_empty() && !JOINERS.contains(&t.core.as_str()))
    };
    let first = runs.first()?.first;
    let last = runs.last()?.last;
    let mut out = Vec::new();
    if !says(&toks[..first]) {
        for (k, run) in runs.iter().enumerate() {
            let next = runs.get(k + 1).map(|r| r.first);
            if !says(&toks[run.last + 1..next.unwrap_or(toks.len())]) {
                return None;
            }
            let end = next.map_or(span.end, |n| toks[n].span.start);
            out.push((toks[run.first].span.start..end, run.codes.clone()));
        }
    } else if !says(&toks[last + 1..]) {
        for (k, run) in runs.iter().enumerate() {
            let prev = k.checked_sub(1).map(|p| runs[p].last);
            if !says(&toks[prev.map_or(0, |p| p + 1)..run.first]) {
                return None;
            }
            let start = prev.map_or(span.start, |p| toks[p].span.end);
            out.push((start..toks[run.last].span.end, run.codes.clone()));
        }
    } else {
        return None;
    }
    Some(out)
}

/// The runs of codes in `toks`: codes with only `and`, `&` or
/// punctuation between them share a run.
fn runs(toks: &[Tok]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        let Some(code) = t.code() else { continue };
        let joined = out.last().is_some_and(|r| {
            toks[r.last + 1..i]
                .iter()
                .all(|t| matches!(t.core.as_str(), "and" | "&" | ""))
        });
        match out.last_mut() {
            Some(r) if joined => {
                r.last = i;
                r.codes.push(code);
            }
            _ => out.push(Run {
                first: i,
                last: i,
                codes: vec![code],
            }),
        }
    }
    out
}
