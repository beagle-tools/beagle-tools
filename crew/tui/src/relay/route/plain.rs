//! Answers with no code. A message is answer-shaped only if every part
//! (split at `,` `;` and line breaks) fits this small grammar, and never
//! with a `?` in it:
//!
//! ```text
//! part    := ANSWER+ [ (to|for|on) TARGETS ]      "yes", "yes to 17", "no to the merge"
//!          | ANSWER+ ALL                           "yes all", "approve everything"
//!          | TARGETS ANSWER+                       "17 yes", "gadgets: no", "all yes"
//!          | TARGETS                               joins the answer next to it ("yes to 17, 23")
//! TARGETS := thing (and|& thing)*  |  ALL | the rest
//! ALL     := all | all of it | all of them | everything | both | them
//! thing   := words naming one block in view (`matching::names`), filler ignored
//! ```
//!
//! Each named thing must be exactly one block in view, or nothing is
//! relayed and the manager hears why. An answer naming nothing reaches
//! every block in view, unless another part names one. With one part
//! every target gets the whole message; with several, each block gets
//! only its own part, so `yes to 17, no to 23` never gives `no` to 17. A
//! message that doesn't fit, while exactly one block is in view and its
//! first word besides `ok`, `okay`, `sure`, `please` and `just` is an
//! answer word, is the whole answer to that block. Those five are dropped
//! everywhere and never answer on their own (`ok, thanks` is chat; `ok
//! yes`, `ok, do it` and `just yes to all` answer). A message that, read whole, has a `?` or
//! answers nothing may still hold an answer sentence (`sentences.rs`).

use std::ops::Range;

use super::matching::{answer_run, names, starts_answer, targets, Pol, Spec, SOFT};
use super::{describe, parts, sentences, tidy, tokens, Named, Routing};

/// Parts that are only thanks, skipped (`yes, thanks`).
const THANKS: &[&[&str]] = &[
    &["thanks"],
    &["thank", "you"],
    &["thx"],
    &["ty"],
    &["cheers"],
];

/// Words a part may start with, dropped (`yes to 17, and no to 23`).
const LEADS: &[&str] = &["and", "&", "but"];

/// One part of an answer-shaped message.
enum Kind {
    /// Answer words only.
    Answer(Pol),
    /// Answer words and targets; `true` when the targets come first.
    To(Pol, Spec, bool),
    /// Targets only, each word naming some open block.
    Bare(Spec),
}

/// One answer and what it names, once bare parts joined it.
pub(super) struct Group {
    pub span: Range<usize>,
    pub pol: Pol,
    pub spec: Option<Spec>,
    /// Its answer part named targets itself (`yes to 17`, `17 yes`).
    pub to: bool,
}

/// What the grammar made of a message.
pub(super) enum Read {
    Groups(Vec<Group>),
    Unclear(String),
    NotAnAnswer,
}

/// Routes the codeless `prompt` among `view`, the blocks in view
/// (`blocks`: every open block).
pub(super) fn route(prompt: &str, blocks: &[Named], view: &[&Named]) -> Routing {
    if blocks.is_empty() {
        return Routing::default();
    }
    let whole = if prompt.contains('?') {
        Routing::default()
    } else {
        whole(prompt, blocks, view)
    };
    if !whole.targets.is_empty() {
        return whole;
    }
    sentences::route(prompt, blocks, view).unwrap_or(whole)
}

/// The message read whole, as one answer.
fn whole(prompt: &str, blocks: &[Named], view: &[&Named]) -> Routing {
    let groups = match read(prompt, blocks) {
        Read::Groups(g) => g,
        Read::Unclear(why) => return problem(&why, view),
        Read::NotAnAnswer => return fallback(prompt, view),
    };
    match resolve(prompt, &groups, view) {
        Ok(targets) => Routing {
            targets,
            ..Routing::default()
        },
        Err(why) => problem(&why, view),
    }
}

/// A message that doesn't fit: the whole answer to the one block in view
/// when it starts with an answer word.
fn fallback(prompt: &str, view: &[&Named]) -> Routing {
    let words: Vec<String> = tokens(prompt, 0..prompt.len())
        .into_iter()
        .map(|t| t.core)
        .filter(|w| !w.is_empty() && !SOFT.contains(&w.as_str()))
        .collect();
    if !starts_answer(&words) {
        return Routing::default();
    }
    match view {
        [one] => Routing {
            targets: vec![(one.code.clone(), prompt.trim().to_owned())],
            ..Routing::default()
        },
        [] => Routing::default(),
        _ => problem(
            "it reads like an answer, but crew can't tell which block it answers",
            view,
        ),
    }
}

pub(super) fn problem(why: &str, view: &[&Named]) -> Routing {
    let shown: Vec<String> = view.iter().map(|b| describe(b)).collect();
    Routing {
        problem: Some(format!(
            "{why}, so nothing was relayed. Blocks shown to the user: {}. Ask the user which \
             they mean (its task number, or its code)",
            shown.join("; ")
        )),
        ..Routing::default()
    }
}

/// `prompt`'s parts, read by the grammar and grouped.
pub(super) fn read(prompt: &str, blocks: &[Named]) -> Read {
    let mut seq: Vec<(Range<usize>, Kind)> = Vec::new();
    for span in parts(prompt) {
        let mut words: Vec<String> = tokens(prompt, span.clone())
            .into_iter()
            .map(|t| t.core)
            .filter(|w| !w.is_empty() && !SOFT.contains(&w.as_str()))
            .collect();
        while words.first().is_some_and(|w| LEADS.contains(&w.as_str())) {
            words.remove(0);
        }
        if words.is_empty() || THANKS.iter().any(|t| words == *t) {
            continue;
        }
        let Some(kind) = parse(&words, blocks) else {
            return Read::NotAnAnswer;
        };
        seq.push((span, kind));
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut run: Vec<(Range<usize>, Spec)> = Vec::new();
    // Whether the last group may take targets after it.
    let mut open = false;
    for (span, kind) in seq {
        // `before`: it may take targets before it; `after`: after it.
        let (pol, spec, before, mut after) = match kind {
            Kind::Bare(spec) => {
                run.push((span, spec));
                continue;
            }
            Kind::Answer(pol) => (pol, None, true, true),
            Kind::To(pol, spec, first) => (pol, Some(spec), first, !first),
        };
        let mut group = Group {
            span,
            pol,
            to: spec.is_some(),
            spec,
        };
        if !run.is_empty() {
            let back = open && !groups.is_empty();
            let text = || {
                let words: Vec<&str> = run.iter().map(|(s, _)| prompt[s.clone()].trim()).collect();
                words.join(", ")
            };
            match (back, before) {
                (true, true) => {
                    return Read::Unclear(format!(
                        "it is unclear which answer \"{}\" goes with",
                        text()
                    ))
                }
                (true, false) => {
                    if let Some(last) = groups.last_mut() {
                        if !join(last, &mut run) {
                            return Read::NotAnAnswer;
                        }
                    }
                }
                (false, true) => {
                    if !join(&mut group, &mut run) {
                        return Read::NotAnAnswer;
                    }
                    after = false;
                }
                (false, false) => return Read::NotAnAnswer,
            }
        }
        open = after;
        groups.push(group);
    }
    if !run.is_empty() {
        let joined = open && groups.last_mut().is_some_and(|last| join(last, &mut run));
        if !joined {
            return Read::NotAnAnswer;
        }
    }
    if groups.is_empty() {
        Read::NotAnAnswer
    } else {
        Read::Groups(groups)
    }
}

/// Moves `run`'s targets into `g` (widening its span over them); `false`
/// when they don't mix (`all` with named things).
fn join(g: &mut Group, run: &mut Vec<(Range<usize>, Spec)>) -> bool {
    for (span, spec) in run.drain(..) {
        g.span = g.span.start.min(span.start)..g.span.end.max(span.end);
        g.spec = match (g.spec.take(), spec) {
            (None, s) => Some(s),
            (Some(Spec::Each(mut a)), Spec::Each(b)) => {
                a.extend(b);
                Some(Spec::Each(a))
            }
            _ => return false,
        };
    }
    true
}

/// One part's words by the grammar; `None` when they don't fit.
fn parse(words: &[String], blocks: &[Named]) -> Option<Kind> {
    let known = |spec: Spec| known(spec, blocks);
    if let Some((n, pol)) = answer_run(words) {
        if n == words.len() {
            return Some(Kind::Answer(pol));
        }
        if !matches!(words[n].as_str(), "to" | "for" | "on") {
            // `yes all`, `approve everything`: only "all" may follow
            // without a `to`.
            let all = targets(&words[n..]).filter(|s| *s == Spec::All);
            return all.map(|s| Kind::To(pol, s, false));
        }
        return targets(&words[n + 1..]).map(|s| Kind::To(pol, s, false));
    }
    if starts_answer(words) {
        return None;
    }
    for i in 1..words.len() {
        if let Some((_, pol)) = answer_run(&words[i..]).filter(|(n, _)| i + n == words.len()) {
            return known(targets(&words[..i])?).map(|s| Kind::To(pol, s, true));
        }
    }
    known(targets(words)?).map(Kind::Bare)
}

/// `spec`, when each word of its things names some open block.
pub(super) fn known(spec: Spec, blocks: &[Named]) -> Option<Spec> {
    match &spec {
        Spec::Each(each) => each
            .iter()
            .flatten()
            .all(|w| blocks.iter().any(|b| names(w, b)))
            .then_some(spec),
        _ => Some(spec),
    }
}

/// `(code, answer)` for every block `groups` name among `view`.
fn resolve(
    prompt: &str,
    groups: &[Group],
    view: &[&Named],
) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (code, gs) in reach(prompt, groups, view)? {
        let answer = if groups.len() == 1 {
            prompt.trim().to_owned()
        } else {
            let texts: Vec<String> = gs
                .iter()
                .map(|&gi| tidy(&prompt[groups[gi].span.clone()]))
                .collect();
            texts.join(", ")
        };
        out.push((code, answer));
    }
    Ok(out)
}

/// Every block `groups` name among `view`, in the order named, with the
/// groups that reach it; why not, when a thing names no one block, an
/// answer names nothing while another names a block, or a block would
/// get both a yes and a no.
pub(super) fn reach(
    prompt: &str,
    groups: &[Group],
    view: &[&Named],
) -> Result<Vec<(String, Vec<usize>)>, String> {
    let mut hit: Vec<(String, Vec<usize>)> = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        if let Some(Spec::Each(each)) = &g.spec {
            for thing in each {
                add(&mut hit, &one_block(thing, view)?, gi);
            }
        }
    }
    let named: Vec<String> = hit.iter().map(|(c, _)| c.clone()).collect();
    for (gi, g) in groups.iter().enumerate() {
        let reach: Vec<&&Named> = match &g.spec {
            None if !named.is_empty() => {
                return Err(format!(
                    "\"{}\" doesn't say which block it answers, while another part names one",
                    tidy(&prompt[g.span.clone()])
                ))
            }
            None | Some(Spec::All) => view.iter().collect(),
            Some(Spec::Rest) => view.iter().filter(|b| !named.contains(&b.code)).collect(),
            Some(Spec::Each(_)) => continue,
        };
        if reach.is_empty() {
            return Err("\"the rest\" leaves no block".to_owned());
        }
        for b in reach {
            add(&mut hit, &b.code, gi);
        }
    }
    for (code, gs) in &hit {
        if gs.iter().any(|&gi| groups[gi].pol != groups[gs[0]].pol) {
            return Err(format!("{code} would get both a yes and a no"));
        }
    }
    Ok(hit)
}

/// Notes that group `gi` reaches `code`.
fn add(hit: &mut Vec<(String, Vec<usize>)>, code: &str, gi: usize) {
    match hit.iter_mut().find(|(c, _)| c == code) {
        Some((_, gs)) if !gs.contains(&gi) => gs.push(gi),
        Some(_) => {}
        None => hit.push((code.to_owned(), vec![gi])),
    }
}

/// The one block in `view` that every word of `thing` names.
fn one_block(thing: &[String], view: &[&Named]) -> Result<String, String> {
    let said = thing.join(" ");
    let mut left: Vec<&Named> = view.to_vec();
    for w in thing {
        if !view.iter().any(|b| names(w, b)) {
            return Err(format!("\"{said}\" names no block shown to the user"));
        }
        left.retain(|b| names(w, b));
    }
    let mut codes: Vec<&str> = Vec::new();
    for b in &left {
        if !codes.contains(&b.code.as_str()) {
            codes.push(&b.code);
        }
    }
    match codes.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => Err(format!("no one block matches all of \"{said}\"")),
        _ => {
            let which: Vec<String> = left.iter().map(|b| describe(b)).collect();
            Err(format!(
                "\"{said}\" matches more than one block ({})",
                which.join("; ")
            ))
        }
    }
}
