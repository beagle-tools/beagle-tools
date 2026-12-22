//! An answer sentence inside a longer message (`relay/route/sentences.rs`):
//! the sentence that names its targets answers, questions and prose
//! around it don't, and a sentence crew can't place is never silent. Pure:
//! `relay_plain.rs` has the hook and the watcher.

use crate::relay::route::{plainly_chat, route, Named, Routing};

const A: &str = "z4z3";
const B: &str = "d3v3";

/// The message that relayed nothing (two blocks in view, 22 and 27).
pub(super) const LONG: &str = "Yes, is that not in the merge policies, or is that what the \
     crew merge policies project is? Because technically, you shouldn't need my approval for \
     this. They should know how a PR gets merged, and they drive that PR all the way until \
     merged, or this project all the way in.\n\nThe approval of everything is basically the \
     project in Scout itself, and then PR is getting merged is dependent on the repo. You \
     should have a lot of other things around it, but I feel too involved right now. My \
     answer is yes to both, so they may merge those.";

fn block(code: &str, project: &str, task: &str, question: &str) -> Named {
    Named {
        code: code.to_owned(),
        project: project.to_owned(),
        task: task.to_owned(),
        question: question.to_owned(),
        title: String::new(),
    }
}

/// merge-rules 22 and relay-answers 27, both in view.
fn go(prompt: &str) -> Routing {
    let blocks = [
        block(
            A,
            "merge-rules",
            "22-merge-policy",
            "May leads merge their own PRs once checks pass?",
        ),
        block(
            B,
            "relay-answers",
            "27-finished-project-closes",
            "Close the project when its last PR merges?",
        ),
    ];
    route(prompt, &blocks, &[], &[A.to_owned(), B.to_owned()])
}

fn targets(r: &Routing) -> Vec<(&str, &str)> {
    r.targets
        .iter()
        .map(|(c, a)| (c.as_str(), a.as_str()))
        .collect()
}

fn problem(r: &Routing) -> String {
    assert_eq!(r.targets, Vec::new(), "{r:?}");
    r.problem.clone().expect("a problem for the manager")
}

#[test]
fn the_answer_sentence_in_a_long_message_reaches_both_blocks() {
    let yes = "yes to both, so they may merge those";
    assert_eq!(targets(&go(LONG)), [(A, yes), (B, yes)]);
    assert!(!plainly_chat(LONG), "the hook must route it");
    // Its lead-in and consequence are optional, and a `?` elsewhere is fine.
    assert_eq!(
        targets(&go("Is CI green? Okay, approve both.")),
        [(A, "approve both"), (B, "approve both")]
    );
    assert_eq!(
        targets(&go(
            "Thanks for the summary. Answer: yes to 22 - merge it today"
        )),
        [(A, "yes to 22 - merge it today")]
    );
}

#[test]
fn each_sentence_answers_its_own_block() {
    let r = go("Yes to 22. No to 27.");
    assert_eq!(targets(&r), [(A, "Yes to 22"), (B, "No to 27")]);
    let r = go("Which one is older? No to 27.\nYes to the rest");
    assert_eq!(targets(&r), [(B, "No to 27"), (A, "Yes to the rest")]);
}

#[test]
fn questions_prose_and_bare_answer_words_stay_chat() {
    for chat in [
        "Is that in the merge policies? Or is it the other project?",
        "They should know how a PR gets merged. I feel too involved right now.",
        "Yes, that makes sense. Can you check the PR?",
        "Okay, yes. What does 27 do next?",
        "Ship v0.51.0 first, e.g. tomorrow? Then we'll see.",
        "Why? E.g. yes to 22 works for me.",
    ] {
        assert_eq!(go(chat), Routing::default(), "{chat}");
    }
    assert!(plainly_chat(
        "Is that in the merge policies? Or is it the other project?"
    ));
    assert!(!plainly_chat(
        "Yes, that makes sense. Can you check the PR?"
    ));
}

#[test]
fn a_sentence_crew_cannot_place_relays_nothing_and_says_why() {
    let why = problem(&go("Yes to both. Actually no to 27."));
    assert!(why.contains("both a yes and a no"), "{why}");
    // A sentence of targets alone, next to an answer: which answer is it?
    let why = problem(&go("Yes to 22. 27."));
    assert!(
        why.contains("unclear which answer \"27\" goes with"),
        "{why}"
    );
    assert_eq!(go("22. 27."), Routing::default(), "no answer at all");
    let why = problem(&go("Is it green? Yes to the deploy."));
    assert!(why.contains("names no block shown"), "{why}");
    assert!(why.contains(A) && why.contains(B), "{why}");
    let why = problem(&go("Can we wait? My answer is no to 31."));
    assert!(why.contains("\"31\" names no block"), "{why}");
}

#[test]
fn whole_message_answers_are_unchanged() {
    assert_eq!(targets(&go("yes to 22")), [(A, "yes to 22")]);
    assert_eq!(targets(&go("yes to both")).len(), 2);
    assert_eq!(go("yes to 22?"), Routing::default());
    let why = problem(&go("yes, build it first"));
    assert!(why.contains("reads like an answer"), "{why}");
}
