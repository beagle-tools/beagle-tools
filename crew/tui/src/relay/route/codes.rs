//! Answers that name codes.
//!
//! - **A message that starts with its only code** answers it with the
//!   words after the code, exactly as before codes could stand anywhere
//!   (`k3f7 yes, merge it` → `yes, merge it`; `k3f7 what does B mean?`
//!   relays too).
//! - **Any other code** answers only from its own part: the message splits
//!   at sentence ends (`.` `!` `?` before a space, as `sentences.rs`
//!   splits), `,` `;` and line breaks, and a code gets its part plus the
//!   word-only parts after it, with the codes cut out. Words before it
//!   reach nothing, so `approve the merge, k3f7 no` gives k3f7 `no` and
//!   `k3f7 yes, z7t2 no` never gives `no` to k3f7.
//! - **The `?` rule is per part.** A word-only part with a `?` is chat
//!   around the answers: it reaches no code and blocks none (`can you
//!   check the PR? k3f7 yes` gives k3f7 `yes`), and the word-only parts
//!   after it continue nothing. A code that doesn't lead is only
//!   mentioned, not answered, when its own part has a `?` or no answer
//!   word (`k3f7 should I merge?`, `did crew relay k3f7 yet`). Codes in
//!   the leading code's own part count as leading (`k3f7, z7t2: B`).
//! - **Never silent.** When the message names open codes and relays
//!   nothing, the manager hears each one and why (`k3f7: its part asks a
//!   question`). An unknown code only mentioned is not reported.
//!
//! Grouping, for messages with codes in several parts:
//!
//! - a part with codes and words answers those codes (`yes to k3f7 and
//!   z7t2` gives both `yes`; `k3f7 z7t2 yes` too); with words between
//!   its codes and no comma (`spaced.rs`), a part that starts with a code
//!   gives each code the words after it, up to the next code (`k3f7 yes
//!   z7t2 no`), and one that ends with a code the words before it (`yes
//!   to k3f7 no to z7t2`); any other part with words between its codes
//!   relays nothing;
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
use super::{clauses, tidy, tokens, Routing, Tok};

/// Words that join codes or lead into them, and say nothing themselves.
pub(super) const JOINERS: &[&str] = &["and", "&", "to", "for", "on", "please"];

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
    /// Words only, with a `?`: chat around the answers.
    Chat,
    /// Codes only.
    Codes(Range<usize>, Vec<String>),
}

/// Why a code that doesn't lead was not answered.
const ASKS: &str = "its part asks a question";
/// The same, for a part with no answer word.
const NO_ANSWER: &str = "its part has no answer word";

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
    let mut routing = Routing::default();
    let answering = clauses(prompt)
        .into_iter()
        .any(|c| answers_alone(prompt, c));
    if lead.is_none() && !answering {
        routing.problem = unanswered(&mentioned(prompt, known));
        return routing;
    }
    let mut skipped: Vec<(String, &'static str)> = Vec::new();
    let answered = groups(prompt).and_then(|groups| {
        answers(
            prompt,
            &groups,
            known,
            lead.as_deref(),
            &mut routing.unknown,
            &mut skipped,
        )
    });
    match answered {
        Ok(targets) if targets.is_empty() => routing.problem = unanswered(&skipped),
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

/// Whether part `range` of `prompt` could answer on its own: no `?`, and
/// an answer word.
fn answers_alone(prompt: &str, range: Range<usize>) -> bool {
    let words: Vec<String> = tokens(prompt, range.clone())
        .into_iter()
        .map(|t| t.core)
        .collect();
    !prompt[range].contains('?') && has_answer(&words)
}

/// Each known code of `prompt`, once, with why its own part doesn't
/// answer it (for a message where no part answers).
fn mentioned(prompt: &str, known: &[&str]) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = Vec::new();
    for c in clauses(prompt) {
        let why = if prompt[c.clone()].contains('?') {
            ASKS
        } else {
            NO_ANSWER
        };
        for code in tokens(prompt, c).iter().filter_map(Tok::code) {
            if known.contains(&code.as_str()) && out.iter().all(|(k, _)| *k != code) {
                out.push((code, why));
            }
        }
    }
    out
}

/// The problem for open codes the message names but answers none of
/// (`skipped`: each code and why); `None` when there are none.
fn unanswered(skipped: &[(String, &'static str)]) -> Option<String> {
    let (first, _) = skipped.first()?;
    let why: Vec<String> = skipped.iter().map(|(c, r)| format!("{c}: {r}")).collect();
    Some(format!(
        "the message names open codes but answers none of them ({}), so nothing was relayed. \
         If the user meant to answer, ask them to give each code its answer in a part of its \
         own with no `?`, like \"{first} yes\"",
        why.join("; ")
    ))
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
    for span in clauses(prompt) {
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
        if apart {
            if let Some(subs) = super::spaced::split(prompt, span.clone()) {
                seq.extend(subs.into_iter().map(|(s, c)| Part::Both(s, c, false)));
                continue;
            }
        }
        seq.push(match (codes.is_empty(), words) {
            (true, false) => continue,
            (true, true) if prompt[span.clone()].contains('?') => Part::Chat,
            (true, true) => Part::Words(span),
            (false, true) => Part::Both(span, codes, apart),
            (false, false) => Part::Codes(span, codes),
        });
    }
    let mut groups: Vec<Group> = Vec::new();
    // Whether a word-only part continues the last group (no chat since).
    let mut open = false;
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
            Part::Chat => {
                open = false;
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
            open = true;
        } else if !codes.is_empty() {
            groups.push(Group { span, codes, apart });
            open = true;
        } else if let Some(g) = groups.last_mut().filter(|_| open) {
            g.span.end = span.end;
        }
    }
    if !waiting.is_empty() {
        let Some(g) = groups.last_mut().filter(|_| open) else {
            return Err(unclear(&waiting, "gives no answer for"));
        };
        g.span.end = waiting.last().map_or(g.span.end, |(s, _)| s.end);
        g.codes.extend(waiting.into_iter().flat_map(|(_, c)| c));
    }
    Ok(groups)
}

/// `(code, answer)` for each known code in the groups that answer (one
/// with the leading code `lead`, or with an answer word and no `?` in its
/// own parts); unknown codes there go to `unknown`, and known codes in a
/// group that doesn't answer go to `skipped`, with why.
fn answers(
    prompt: &str,
    groups: &[Group],
    known: &[&str],
    lead: Option<&str>,
    unknown: &mut Vec<String>,
    skipped: &mut Vec<(String, &'static str)>,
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
        let asks = prompt[g.span.clone()].contains('?');
        if !leading && (asks || !has_answer(&words)) {
            let why = if asks { ASKS } else { NO_ANSWER };
            for code in &g.codes {
                if known.contains(&code.as_str()) && skipped.iter().all(|(k, _)| k != code) {
                    skipped.push((code.clone(), why));
                }
            }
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
