//! Answers that name codes.
//!
//! - **A message that starts with its only code** answers it with the
//!   words after the code, exactly as before codes could stand anywhere
//!   (`k3f7 yes, merge it` → `yes, merge it`; `k3f7 what does B mean?`
//!   relays too).
//! - **Any other code** answers only from its own part: the message splits
//!   at `,` `;` and line breaks, and a code gets its part plus the
//!   word-only parts after it, with the codes cut out. Words before it
//!   reach nothing, so `approve the merge, k3f7 no` gives k3f7 `no` and
//!   `k3f7 yes, z7t2 no` never gives `no` to k3f7.
//! - **A code that doesn't lead is only mentioned, not answered,** when
//!   the message has a `?` or its part has no answer word (`did crew relay
//!   k3f7 yet`, `what is k3f7 about?`): nothing is relayed for it and, if
//!   it is unknown, nothing is said. Codes in the leading code's own part
//!   count as leading (`k3f7, z7t2: B`).
//!
//! Grouping, for messages with codes in several parts:
//!
//! - a part with codes and words answers those codes (`yes to k3f7 and
//!   z7t2` gives both `yes`); the codes in an answering part must stand
//!   together, so `k3f7 yes z7t2 no` (no comma) relays nothing;
//! - a part with only words continues the part before it (`k3f7 yes,
//!   merge it, z7t2 no`); words before the first code answer nothing;
//! - parts with only codes at the start join the first part with words
//!   (`k3f7, z7t2: yes`), and at the end the last one (`yes to k3f7,
//!   z7t2`); anywhere else it is unclear which answer they get;
//! - a code answered in two parts is unclear.
//!
//! Anything unclear relays nothing for the whole message.

use std::ops::Range;

use super::matching::has_answer;
use super::{parts, tidy, tokens, Routing, Tok};

/// Words that join codes or lead into them, and say nothing themselves.
const JOINERS: &[&str] = &["and", "&", "to", "for", "on", "please"];

/// A run of parts answered together.
struct Group {
    span: Range<usize>,
    codes: Vec<String>,
    /// Its part has words between its codes.
    apart: bool,
}

/// One part, as code mode sees it.
enum Part {
    /// Codes and words, and whether words stand between the codes.
    Both(Range<usize>, Vec<String>, bool),
    /// Words only.
    Words(Range<usize>),
    /// Codes only.
    Codes(Range<usize>, Vec<String>),
}

/// Routes `prompt`, whose code-shaped words are `shaped`, among the
/// `known` codes (open blocks and permission prompts).
pub(super) fn route(prompt: &str, shaped: &[String], known: &[&str]) -> Routing {
    let lead = super::super::leading_code(prompt);
    let named = tokens(prompt, 0..prompt.len())
        .iter()
        .filter(|t| t.code().is_some())
        .count();
    if let ([code], 1, Some(l)) = (shaped, named, lead.as_deref()) {
        if l == code {
            return if known.contains(&l) {
                Routing {
                    targets: vec![(code.clone(), super::super::answer(prompt).to_owned())],
                    ..Routing::default()
                }
            } else {
                Routing {
                    unknown: vec![code.clone()],
                    ..Routing::default()
                }
            };
        }
    }
    let question = prompt.contains('?');
    let words: Vec<String> = tokens(prompt, 0..prompt.len())
        .into_iter()
        .map(|t| t.core)
        .collect();
    if lead.is_none() && (question || !has_answer(&words)) {
        return Routing::default();
    }
    let mut routing = Routing::default();
    let answered = groups(prompt).and_then(|groups| {
        answers(
            prompt,
            &groups,
            known,
            lead.as_deref(),
            question,
            &mut routing.unknown,
        )
    });
    match answered {
        Ok(targets) => routing.targets = targets,
        Err(why) => {
            routing.problem = Some(format!(
                "the message answers several codes and {why}, so nothing was relayed. Ask the \
                 user to answer each code in its own part, like \"k3f7 yes, z7t2 no\""
            ));
        }
    }
    routing
}

/// `text[range]` with its code-shaped words cut out, and the `and`, `&`
/// next to them and a `to`/`for`/`on` leading into one.
pub(super) fn strip(text: &str, range: Range<usize>) -> String {
    let toks = tokens(text, range.clone());
    let is_code = |i: Option<usize>| i.and_then(|i| toks.get(i)).and_then(Tok::code).is_some();
    let mut cuts: Vec<Range<usize>> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if let Some(code) = t.code() {
            // Only the code's own letters: a `,` or `:` after it stays.
            let word = text[t.span.clone()].to_ascii_lowercase();
            let at = t.span.start + word.find(&code).unwrap_or(0);
            cuts.push(at..at + code.len());
        } else if (matches!(t.core.as_str(), "and" | "&")
            && (is_code(i.checked_sub(1)) || is_code(Some(i + 1))))
            || (matches!(t.core.as_str(), "to" | "for" | "on") && is_code(Some(i + 1)))
        {
            cuts.push(t.span.clone());
        }
    }
    let mut out = String::new();
    let mut pos = range.start;
    for cut in cuts {
        out.push_str(&text[pos..cut.start]);
        pos = cut.end;
    }
    out.push_str(&text[pos..range.end]);
    tidy(&out)
}

/// The parts of `prompt`, grouped by the rules above.
fn groups(prompt: &str) -> Result<Vec<Group>, String> {
    let mut seq: Vec<Part> = Vec::new();
    for span in parts(prompt) {
        let toks = tokens(prompt, span.clone());
        let at: Vec<usize> = (0..toks.len())
            .filter(|&i| toks[i].code().is_some())
            .collect();
        let codes: Vec<String> = at.iter().filter_map(|&i| toks[i].code()).collect();
        let words = toks.iter().any(|t| {
            t.code().is_none() && !t.core.is_empty() && !JOINERS.contains(&t.core.as_str())
        });
        let apart = match (at.first(), at.last()) {
            (Some(&first), Some(&last)) => toks[first..=last]
                .iter()
                .any(|t| t.code().is_none() && !matches!(t.core.as_str(), "and" | "&" | "")),
            _ => false,
        };
        seq.push(match (codes.is_empty(), words) {
            (true, false) => continue,
            (true, true) => Part::Words(span),
            (false, true) => Part::Both(span, codes, apart),
            (false, false) => Part::Codes(span, codes),
        });
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut waiting: Vec<(Range<usize>, Vec<String>)> = Vec::new();
    let unclear = |waiting: &[(Range<usize>, Vec<String>)], what: &str| {
        let named: Vec<&str> = waiting
            .iter()
            .map(|(s, _)| prompt[s.clone()].trim())
            .collect();
        format!("{what} \"{}\"", named.join(", "))
    };
    for part in seq {
        let (span, codes, apart) = match part {
            Part::Codes(span, codes) => {
                waiting.push((span, codes));
                continue;
            }
            Part::Words(span) => (span, Vec::new(), false),
            Part::Both(span, codes, apart) => (span, codes, apart),
        };
        if !waiting.is_empty() {
            if !groups.is_empty() {
                return Err(unclear(&waiting, "it is unclear which answer goes with"));
            }
            let start = waiting[0].0.start;
            let mut all: Vec<String> = waiting.drain(..).flat_map(|(_, c)| c).collect();
            all.extend(codes);
            groups.push(Group {
                span: start..span.end,
                codes: all,
                apart,
            });
        } else if !codes.is_empty() {
            groups.push(Group { span, codes, apart });
        } else if let Some(g) = groups.last_mut() {
            g.span.end = span.end;
        }
    }
    if !waiting.is_empty() {
        let Some(g) = groups.last_mut() else {
            return Err(unclear(&waiting, "gives no answer for"));
        };
        g.span.end = waiting.last().map_or(g.span.end, |(s, _)| s.end);
        g.codes.extend(waiting.into_iter().flat_map(|(_, c)| c));
    }
    Ok(groups)
}

/// `(code, answer)` for each known code in the groups that answer (one
/// with the leading code `lead`, or with an answer word and no `?` in
/// the message); unknown codes there go to `unknown`.
fn answers(
    prompt: &str,
    groups: &[Group],
    known: &[&str],
    lead: Option<&str>,
    question: bool,
    unknown: &mut Vec<String>,
) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for g in groups {
        let answer = strip(prompt, g.span.clone());
        let leading = lead.is_some_and(|l| g.codes.iter().any(|c| c == l));
        let words: Vec<String> = tokens(&answer, 0..answer.len())
            .into_iter()
            .map(|t| t.core)
            .collect();
        if !leading && (question || !has_answer(&words)) {
            continue;
        }
        if g.apart {
            return Err(format!(
                "\"{}\" has words between its codes",
                tidy(&prompt[g.span.clone()])
            ));
        }
        for code in &g.codes {
            if seen.contains(&code.as_str()) {
                return Err(format!("answers {code} twice"));
            }
            seen.push(code);
            if !known.contains(&code.as_str()) {
                unknown.push(code.clone());
                continue;
            }
            if answer.is_empty() {
                return Err(format!("gives no answer for {code}"));
            }
            out.push((code.clone(), answer.clone()));
        }
    }
    Ok(out)
}
