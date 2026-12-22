//! An answer sentence inside a longer codeless message, for when the
//! message read whole (`plain.rs`) has a `?` or answers nothing: "Is that
//! the merge rules project? … My answer is yes to both, so they may merge
//! those."
//!
//! ```text
//! message ──▶ sentences, split at . ! ? and line breaks (not inside
//!             `v0.51.0` or `#274`, not after `e.g.`)
//!   ──▶ drop each with a `?`
//!   ──▶ each: lead-in off ("my answer is", "so", "okay", "just", …),
//!       then a consequence off (", so they …", " so …", " — …"), the
//!       rest read by the grammar
//!   ──▶ it counts only when it names its targets: "yes to both", "no to
//!       17", "17: yes", "approve both"; "Yes." and "Okay, yes." never do
//!   ──▶ none read that way? the first clause that counts (after a `,`
//!       `;`, a `so` or a dash, read to the end, else alone up to its
//!       own `,`): "I can't copy codes, so please just yes to all" ──▶
//!       "yes to all"; a no in an earlier clause doesn't reach it, as
//!       `approves()` reads clauses
//!   ──▶ the counting sentences resolve together among the blocks in view
//!         each block ──▶ its own sentence, from the answer on
//!         a target in no one block in view, or a yes and a no for one
//!         block ──▶ nothing relayed, and the manager hears why
//!         a sentence of targets alone ("Yes to 17. 23.") ──▶ unclear
//!         which answer it goes with: nothing relayed, the manager hears why
//!   no sentence counts ──▶ as read whole (chat, or its problem)
//! ```

use std::ops::Range;

use super::matching::{has_answer, targets, Pol, SOFT};
use super::plain::{known, problem, reach, read, Group, Read};
use super::{tidy, tokens, Named, Routing, Tok};

/// Words a sentence's answer may follow, dropped (`my answer is yes to
/// both`), besides [`SOFT`].
const LEAD_INS: &[&[&str]] = &[
    &["my", "answer", "is"],
    &["the", "answer", "is"],
    &["my", "answer"],
    &["answer"],
    &["i", "say"],
    &["so"],
    &["actually"],
    &["anyway"],
    &["and"],
    &["but"],
];

/// Words that start a consequence after the answer (`yes to both, so
/// they may merge`), cut with what follows.
const THEN: &[&str] = &["so"];

/// Dashes that start a consequence, standing alone.
const DASHES: &[&str] = &["-", "--", "\u{2013}", "\u{2014}"];

/// Abbreviations whose `.` ends no sentence.
const ABBREVIATIONS: &[&str] = &["e.g.", "i.e.", "etc.", "vs.", "cf."];

/// One sentence that answers: its groups, and the text each block it
/// reaches is given.
struct Said {
    groups: Vec<Group>,
    text: String,
}

/// The routing of the answer sentences in `prompt` among `view` (`blocks`:
/// every open block); `None` when no sentence counts.
pub(super) fn route(prompt: &str, blocks: &[Named], view: &[&Named]) -> Option<Routing> {
    let mut said: Vec<Said> = Vec::new();
    // The first sentence that is only targets naming open blocks.
    let mut bare: Option<String> = None;
    for s in sentences(prompt) {
        if prompt[s.clone()].contains('?') {
            continue;
        }
        let Some((whole, start)) = answer_part(prompt, s.clone()) else {
            continue;
        };
        let found = match counts(prompt, whole.clone(), blocks) {
            Ok(None) => later(prompt, s.clone(), blocks),
            found => found.map(|g| g.map(|g| (g, whole.clone(), start))),
        };
        let (groups, core, from) = match found {
            Ok(Some(found)) => found,
            Err(why) => return Some(problem(&why, view)),
            Ok(None) => {
                let words = words(prompt, whole.clone());
                let named = targets(&words).and_then(|t| known(t, blocks));
                if bare.is_none() && named.is_some() {
                    let text = tidy(&prompt[whole]);
                    bare = Some(text.trim_end_matches(['.', '!']).to_owned());
                }
                continue;
            }
        };
        let groups = groups
            .into_iter()
            .map(|g| Group {
                span: g.span.start + core.start..g.span.end + core.start,
                ..g
            })
            .collect();
        let text = tidy(&prompt[from..s.end]);
        said.push(Said {
            groups,
            text: text.trim_end_matches(['.', '!']).to_owned(),
        });
    }
    if said.is_empty() {
        return None;
    }
    if let Some(b) = bare {
        let why = format!("it is unclear which answer \"{b}\" goes with");
        return Some(problem(&why, view));
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    for (si, s) in said.iter_mut().enumerate() {
        owner.extend(s.groups.iter().map(|_| si));
        groups.append(&mut s.groups);
    }
    let hit = match reach(prompt, &groups, view) {
        Ok(hit) => hit,
        Err(why) => return Some(problem(&why, view)),
    };
    let mut out = Vec::new();
    for (code, gs) in hit {
        let mut texts: Vec<&str> = Vec::new();
        for gi in gs {
            let text = said[owner[gi]].text.as_str();
            if !texts.iter().any(|t| t.eq_ignore_ascii_case(text)) {
                texts.push(text);
            }
        }
        out.push((code, texts.join(" ")));
    }
    Some(Routing {
        targets: out,
        ..Routing::default()
    })
}

/// Whether some sentence of `prompt` without a `?` has an answer word, so
/// a message with a `?` may still answer.
pub(super) fn may_answer(prompt: &str) -> bool {
    sentences(prompt).into_iter().any(|s| {
        let words: Vec<String> = tokens(prompt, s.clone())
            .into_iter()
            .map(|t| t.core)
            .collect();
        !prompt[s].contains('?') && has_answer(&words)
    })
}

/// The sentences of `text`, each ending at a line break or at `.` `!` `?`
/// followed by a space or the end (its mark kept).
pub(super) fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        let spaced = chars.peek().is_none_or(|&(_, c)| c.is_whitespace());
        let ends = match ch {
            '\n' => true,
            '.' => spaced && !abbreviation(&text[start..=i]),
            '!' | '?' => spaced,
            _ => false,
        };
        if ends {
            out.push(start..i + 1);
            start = i + 1;
        }
    }
    if start < text.len() {
        out.push(start..text.len());
    }
    out
}

/// Whether `upto` ends with an abbreviation (`e.g.`).
fn abbreviation(upto: &str) -> bool {
    let word = upto
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or_default()
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    ABBREVIATIONS.contains(&word.as_str())
}

/// Sentence `s` less its lead-in: the part the grammar reads (a
/// consequence cut too), and where the answer starts.
fn answer_part(prompt: &str, s: Range<usize>) -> Option<(Range<usize>, usize)> {
    answer_from(prompt, &tokens(prompt, s.clone()), 0, s.end)
}

/// The answer from word `i` of a sentence (`toks`, ending at `end`), as
/// [`answer_part`] reads it.
fn answer_from(
    prompt: &str,
    toks: &[Tok],
    mut i: usize,
    end: usize,
) -> Option<(Range<usize>, usize)> {
    let at = |i: usize, words: &[&str]| {
        toks.get(i..i + words.len())
            .is_some_and(|run| run.iter().zip(words).all(|(t, w)| t.core == *w))
    };
    while i < toks.len() {
        if let Some(lead) = LEAD_INS.iter().find(|lead| at(i, lead)) {
            i += lead.len();
        } else if toks[i].core.is_empty() || SOFT.contains(&toks[i].core.as_str()) {
            i += 1;
        } else {
            break;
        }
    }
    let first = toks.get(i)?.span.start;
    let end = (i + 1..toks.len())
        .find(|&j| then(prompt, &toks[j]))
        .map_or(end, |j| toks[j - 1].span.end);
    Some((first..end, first))
}

/// Whether `t` starts a consequence (`so`, a dash standing alone).
fn then(prompt: &str, t: &Tok) -> bool {
    THEN.contains(&t.core.as_str()) || DASHES.contains(&prompt[t.span.clone()].trim())
}

/// The groups of `prompt[core]` when it counts: names its targets, or is
/// `approve TARGETS`; why not, when the grammar finds it unclear.
fn counts(
    prompt: &str,
    core: Range<usize>,
    blocks: &[Named],
) -> Result<Option<Vec<Group>>, String> {
    match read(&prompt[core.clone()], blocks) {
        Read::Groups(groups) if groups.iter().any(|g| g.to) => Ok(Some(groups)),
        Read::Unclear(why) => Err(why),
        _ => Ok(approve(prompt, core, blocks).map(|g| vec![g])),
    }
}

/// For sentence `s` that doesn't count read whole: the first clause that
/// does (after a `,` `;`, a `so` or a dash: "I can't copy codes, so just
/// yes to all"), read to the sentence's end, else alone up to its own
/// `,` or `;` ("yes to all, I can't copy codes"). Its groups, what was
/// read, and where the answer starts.
fn later(prompt: &str, s: Range<usize>, blocks: &[Named]) -> Found {
    let toks = tokens(prompt, s.clone());
    let closes = |t: &Tok| prompt[t.span.clone()].ends_with([',', ';']);
    for j in 0..toks.len() {
        let starts = j == 0 || closes(&toks[j - 1]) || then(prompt, &toks[j - 1]);
        let Some((full, from)) = starts
            .then(|| answer_from(prompt, &toks, j, s.end))
            .flatten()
        else {
            continue;
        };
        let alone = toks
            .iter()
            .find(|t| t.span.start >= from && closes(t))
            .map_or(full.clone(), |t| from..t.span.end - 1);
        for core in [full, alone] {
            if let Some(groups) = counts(prompt, core.clone(), blocks)? {
                return Ok(Some((groups, core, from)));
            }
        }
    }
    Ok(None)
}

/// A counting clause: its groups, what was read, and where its answer
/// starts.
type Found = Result<Option<(Vec<Group>, Range<usize>, usize)>, String>;

/// `approve TARGETS` (no `to`), every thing naming some open block:
/// "approve both", "approve 17".
fn approve(prompt: &str, core: Range<usize>, blocks: &[Named]) -> Option<Group> {
    let words = words(prompt, core.clone());
    let (first, rest) = words.split_first()?;
    if !matches!(first.as_str(), "approve" | "approved") || rest.is_empty() {
        return None;
    }
    if prompt[core.clone()].contains([',', ';']) {
        return None;
    }
    let spec = known(targets(rest)?, blocks)?;
    Some(Group {
        span: 0..core.len(),
        pol: Pol::Yes,
        spec: Some(spec),
        to: true,
    })
}

/// The words of `prompt[range]`, less [`SOFT`] ones.
fn words(prompt: &str, range: Range<usize>) -> Vec<String> {
    tokens(prompt, range)
        .into_iter()
        .map(|t| t.core)
        .filter(|w| !w.is_empty() && !SOFT.contains(&w.as_str()))
        .collect()
}
