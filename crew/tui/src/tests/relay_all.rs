//! "Yes to all" in any wording, and codes answered one after another
//! with no commas (`relay/route/`): the two messages a user typed on a
//! phone, with four blocks shown, that crew refused. Pure routing.

use crate::relay::route::{plainly_chat, route, Named, Routing};
use crate::repo_rules::approval::approves;

const K: &str = "k4z7";
const D: &str = "d2u8";
const Y: &str = "y7v6";
const N: &str = "n8y6";

/// Message A: no code, said twice, around prose.
const ALL: &str = "Yes to all. I don't have copy and paste ability right now, so please \
     just yes to all.";

fn block(code: &str, project: &str, task: &str) -> Named {
    Named {
        code: code.to_owned(),
        project: project.to_owned(),
        task: task.to_owned(),
        question: "Merge it?".to_owned(),
        title: String::new(),
    }
}

/// Routes `prompt` with four blocks open and every one in view.
fn go(prompt: &str) -> Routing {
    let blocks = [
        block(K, "alpha", "01-ship"),
        block(D, "beta", "02-keys"),
        block(Y, "gamma", "03-docs"),
        block(N, "delta", "04-release"),
    ];
    let view: Vec<String> = blocks.iter().map(|b| b.code.clone()).collect();
    route(prompt, &blocks, &[], &view)
}

fn targets(r: &Routing) -> Vec<(&str, &str)> {
    r.targets
        .iter()
        .map(|(c, a)| (c.as_str(), a.as_str()))
        .collect()
}

/// Asserts `prompt` answers all four blocks, each with a yes that
/// `rules apply --approved` accepts.
fn all_yes(prompt: &str) {
    let r = go(prompt);
    let codes: Vec<&str> = r.targets.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(codes, [K, D, Y, N], "{prompt}: {r:?}");
    assert_eq!((r.problem.clone(), r.unknown.len()), (None, 0), "{prompt}");
    for (_, answer) in &r.targets {
        assert!(approves(answer), "{prompt}: {answer:?} must approve");
    }
}

#[test]
fn message_a_yes_to_all_twice_around_prose_answers_every_block() {
    assert!(!plainly_chat(ALL));
    all_yes(ALL);
    assert_eq!(targets(&go(ALL))[0], (K, "Yes to all"));
}

#[test]
fn message_b_codes_each_followed_by_its_answer_with_no_commas() {
    let r = go(&format!("{K} yes {D} yes {Y} yes {N} yes"));
    assert_eq!(
        targets(&r),
        [(K, "yes"), (D, "yes"), (Y, "yes"), (N, "yes")]
    );
    assert_eq!(r.problem, None);
}

#[test]
fn yes_to_all_in_any_wording_answers_every_block_in_view() {
    for prompt in [
        "yes to all",
        "yes to everything",
        "yes to all of them",
        "yes all",
        "all yes",
        "approve all",
        "approve everything",
        "just yes to all",
        "please yes to all",
        "ok yes to all",
        "Yes to all. Yes to all!",
        "I don't have copy and paste ability right now, so please just yes to all.",
        "I can't copy codes, yes to all",
        "I can't copy codes so just yes to all",
        "Which one is first? Anyway yes to all.",
        "yes to all, I can't copy the codes",
    ] {
        all_yes(prompt);
    }
}

#[test]
fn yes_to_all_reaches_only_the_blocks_in_view() {
    let blocks = [block(K, "alpha", "01-ship"), block(D, "beta", "02-keys")];
    let r = route("just yes to all", &blocks, &[], &[D.to_owned()]);
    assert_eq!(targets(&r), [(D, "just yes to all")]);
    // No block in view (none open): nothing, as before.
    assert_eq!(route("yes to all", &[], &[], &[]), Routing::default());
}

#[test]
fn a_negated_yes_to_all_never_approves() {
    for chat in [
        "don't say yes to all",
        "not yes to all",
        "I can't say yes to all",
        "never yes to all",
        "should I say yes to all?",
    ] {
        let r = go(chat);
        assert_eq!(r.targets, Vec::new(), "{chat}: {r:?}");
    }
    let r = go("no to all");
    assert_eq!(r.targets.len(), 4);
    assert!(r.targets.iter().all(|(_, a)| !approves(a)), "{r:?}");
    // A yes to all beside a no for one block relays nothing.
    let r = go("Yes to all. No to 02.");
    assert!(r.targets.is_empty() && r.problem.is_some(), "{r:?}");
}

#[test]
fn spaced_codes_take_the_words_up_to_the_next_code() {
    let r = go(&format!("{K} yes {D} no"));
    assert_eq!(targets(&r), [(K, "yes"), (D, "no")]);
    let r = go(&format!("{K} yes merge it {D} no wait for CI"));
    assert_eq!(targets(&r), [(K, "yes merge it"), (D, "no wait for CI")]);
    // A part after a comma continues the last code, as before.
    let r = go(&format!("{K} yes {D} no, wait for CI"));
    assert_eq!(targets(&r), [(K, "yes"), (D, "no, wait for CI")]);
    // Codes run together still share the answer after them.
    let r = go(&format!("{K} {D} yes"));
    assert_eq!(targets(&r), [(K, "yes"), (D, "yes")]);
    let r = go(&format!("{K} and {D} yes {Y} no"));
    assert_eq!(targets(&r), [(K, "yes"), (D, "yes"), (Y, "no")]);
    // Answers before their codes, when the part ends with a code.
    let r = go(&format!("yes {K} no {D}"));
    assert_eq!(targets(&r), [(K, "yes"), (D, "no")]);
    let r = go(&format!("yes to {K} no to {D}"));
    assert_eq!(targets(&r), [(K, "yes"), (D, "no")]);
}

#[test]
fn spaced_codes_that_stay_ambiguous_relay_nothing() {
    for unclear in [
        // Words at both ends: which code does "no" go with?
        format!("yes {K} no {D} maybe"),
        // A code at both ends: the last one has no answer of its own.
        format!("{K} yes {D} no {Y}"),
        format!("{K} yes {K} no"),
    ] {
        let r = go(&unclear);
        assert_eq!(r.targets, Vec::new(), "{unclear}: {r:?}");
        let why = r.problem.expect("a problem for the manager");
        assert!(why.contains("several codes"), "{unclear}: {why}");
    }
}

#[test]
fn approves_skips_words_that_say_neither_yes_nor_no() {
    for yes in [
        "ok yes to all",
        "please yes to all",
        "just yes",
        "all yes",
        "all of them yes",
        "Sure, yes",
    ] {
        assert!(approves(yes), "{yes}");
    }
    for no in [
        "ok no",
        "all no",
        "please don't",
        "ok",
        "all",
        "just not yet",
    ] {
        assert!(!approves(no), "{no}");
    }
}
