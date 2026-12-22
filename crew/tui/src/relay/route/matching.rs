//! The words of a codeless answer: answer words, and what names a block.

use super::Named;

/// Whether an answer says yes or no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pol {
    /// Yes, approve, go ahead, …
    Yes,
    /// No, nope, don't.
    No,
}

/// The answer phrases that say yes. `ok`, `okay` and `sure` are not
/// among them: people say them to acknowledge, not to answer
/// ([`SOFT`]).
const YES: &[&[&str]] = &[
    &["yes"],
    &["yep"],
    &["yeah"],
    &["yup"],
    &["approve"],
    &["approved"],
    &["lgtm"],
    &["go", "ahead"],
    &["do", "it"],
    &["merge", "it"],
    &["ship", "it"],
];

/// The answer phrases that say no.
const NO: &[&[&str]] = &[&["no"], &["nope"], &["don't"], &["dont"]];

/// Words that soften an answer but are none (`ok yes`, `sure, do it`,
/// `just yes to all`): dropped from a codeless message, never enough on
/// their own.
pub(super) const SOFT: &[&str] = &["ok", "okay", "sure", "please", "just"];

/// Words ignored among targets (`yes to the PR #17`).
const FILLER: &[&str] = &["the", "a", "an", "pr", "task", "#", "of", "it", "please"];

/// The answer phrase `words` starts with: how many words, and its sense.
fn phrase_at(words: &[String]) -> Option<(usize, Pol)> {
    let starts = |p: &[&str]| p.len() <= words.len() && p.iter().zip(words).all(|(a, b)| a == b);
    let yes = YES
        .iter()
        .filter(|p| starts(p))
        .map(|p| (p.len(), Pol::Yes));
    let no = NO.iter().filter(|p| starts(p)).map(|p| (p.len(), Pol::No));
    yes.chain(no).max_by_key(|(n, _)| *n)
}

/// Whether `words` starts with a whole answer phrase (`yes`, `go
/// ahead`; `go` alone is not one).
pub(super) fn starts_answer(words: &[String]) -> bool {
    phrase_at(words).is_some()
}

/// Whether a whole answer phrase stands anywhere in `words`.
pub(super) fn has_answer(words: &[String]) -> bool {
    (0..words.len()).any(|i| phrase_at(&words[i..]).is_some())
}

/// How many leading words of `words` are answer phrases, and their
/// sense; `None` when none are, or they say both yes and no.
pub(super) fn answer_run(words: &[String]) -> Option<(usize, Pol)> {
    let (mut at, mut pol) = (0, None);
    while let Some((n, p)) = phrase_at(&words[at..]) {
        if pol.is_some_and(|q| q != p) {
            return None;
        }
        pol = Some(p);
        at += n;
    }
    pol.map(|p| (at, p))
}

/// What a list of targets names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Spec {
    /// Things named one by one (each its words, filler dropped).
    Each(Vec<Vec<String>>),
    /// `all`, `all of it`, `everything`, `both`, `them`: every block in view.
    All,
    /// `the rest`: every block in view no other part names.
    Rest,
}

/// `words` read as targets joined by `and`/`&`; `None` when a named thing
/// is only filler (`yes to it`).
pub(super) fn targets(words: &[String]) -> Option<Spec> {
    let kept: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !FILLER.contains(w))
        .collect();
    match kept.as_slice() {
        ["all" | "everything" | "both" | "them"] | ["all" | "both", "them"] => {
            return Some(Spec::All)
        }
        ["rest"] | ["rest", "them"] => return Some(Spec::Rest),
        _ => {}
    }
    let mut each = vec![Vec::new()];
    for w in words {
        match w.as_str() {
            "and" | "&" => each.push(Vec::new()),
            w if FILLER.contains(&w) => {}
            w => each.last_mut()?.push(w.to_owned()),
        }
    }
    each.iter()
        .all(|n| !n.is_empty())
        .then_some(Spec::Each(each))
}

/// Whether `token` names block `b`: its task number (`17`, `#17`), a PR
/// number its question mentions (`#12`, `PR 12`), its project or a
/// dash-separated piece of it, or a word of 4+ letters from its
/// question, title or task id. Case-insensitive (`token` is lowercase).
pub(super) fn names(token: &str, b: &Named) -> bool {
    let digits = token
        .strip_prefix("pr")
        .unwrap_or(token)
        .trim_start_matches('#');
    if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        let n = digits.parse::<u64>().ok();
        return n
            .is_some_and(|n| number(&b.task) == Some(n) || pr_numbers(&b.question).contains(&n));
    }
    let project = b.project.to_lowercase();
    if token == project {
        return true;
    }
    if token.chars().count() < 4 {
        return false;
    }
    project.split('-').any(|p| p == token)
        || [b.question.as_str(), b.title.as_str(), b.task.as_str()]
            .iter()
            .any(|text| long_words(text).any(|w| w == token))
}

/// The leading number of a task id (`17` of `17-per-repo-pr-playbook`).
fn number(task: &str) -> Option<u64> {
    let digits: String = task.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The pull request numbers `question` mentions: `#12`, `PR 12`, `PR
/// #12`, `pr#12` and `…/pull/12`.
fn pr_numbers(question: &str) -> Vec<u64> {
    let lower = question.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let num = |s: &str| -> Option<u64> {
        let d: String = s.chars().take_while(char::is_ascii_digit).collect();
        d.parse().ok()
    };
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let w = w.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '#');
        if let Some(rest) = w.strip_prefix("pr#").or_else(|| w.strip_prefix('#')) {
            out.push(num(rest));
        } else if w.trim_end_matches(':') == "pr" {
            if let Some(next) = words.get(i + 1) {
                out.push(num(next.trim_start_matches('#')));
            }
        }
        if let Some((_, rest)) = w.split_once("/pull/") {
            out.push(num(rest));
        }
    }
    out.into_iter().flatten().collect()
}

/// The lowercase words of 4+ letters or digits in `text`.
fn long_words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_lowercase)
}
