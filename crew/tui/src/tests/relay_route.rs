//! Routing a prompt typed in the manager chat (`relay/route/`): codes
//! anywhere, plain answers to the blocks in view, and nothing relayed when
//! it is unclear. Pure: no hook, no watcher (`relay_plain.rs` has those).

use crate::relay::route::{in_view, route, Named, Routing};
use crate::relay::OpenBlock;

const A: &str = "k3f7";
const B: &str = "z7t2";
const C: &str = "m4p8";
const DIALOG: &str = "d4g5";

fn block(code: &str, project: &str, task: &str, question: &str) -> Named {
    Named {
        code: code.to_owned(),
        project: project.to_owned(),
        task: task.to_owned(),
        question: question.to_owned(),
        title: String::new(),
    }
}

/// gadgets-api 17 (merge), widgets 23 (deploy keys), alpha 05 (release).
fn blocks() -> Vec<Named> {
    vec![
        block(
            A,
            "gadgets-api",
            "17-per-repo-pr-playbook",
            "Merge PR #41 now?",
        ),
        block(
            B,
            "widgets",
            "23-rotate-keys",
            "Rotate the deploy keys today?",
        ),
        block(C, "alpha", "05-release", "Cut the release from main?"),
    ]
}

fn codes(of: &[&str]) -> Vec<String> {
    of.iter().map(|c| (*c).to_owned()).collect()
}

/// Routes `prompt` with the blocks `view` in view and one permission
/// prompt open.
fn go(prompt: &str, view: &[&str]) -> Routing {
    route(prompt, &blocks(), &codes(&[DIALOG]), &codes(view))
}

fn targets(r: &Routing) -> Vec<(&str, &str)> {
    r.targets
        .iter()
        .map(|(c, a)| (c.as_str(), a.as_str()))
        .collect()
}

fn nothing(r: &Routing) -> String {
    assert_eq!(r.targets, Vec::new(), "{r:?}");
    r.problem.clone().unwrap_or_default()
}

#[test]
fn yes_with_one_block_in_view_answers_it() {
    assert_eq!(targets(&go("yes", &[A])), [(A, "yes")]);
    assert_eq!(
        targets(&go("Yes, merge it.", &[A])),
        [(A, "Yes, merge it.")]
    );
}

#[test]
fn yes_to_all_of_it_reaches_every_block_in_view() {
    let r = go("yes to all of it", &[A, B]);
    assert_eq!(
        targets(&r),
        [(A, "yes to all of it"), (B, "yes to all of it")]
    );
    assert_eq!(targets(&go("yes", &[A, B])).len(), 2);
    assert_eq!(targets(&go("yes for both", &[A, B])).len(), 2);
}

#[test]
fn a_named_task_number_reaches_only_that_block() {
    assert_eq!(targets(&go("yes to 17", &[A, B])), [(A, "yes to 17")]);
    assert_eq!(targets(&go("yes to #23", &[A, B])), [(B, "yes to #23")]);
    assert_eq!(targets(&go("17 yes", &[A, B])), [(A, "17 yes")]);
    assert_eq!(targets(&go("gadgets: no", &[A, B])), [(A, "gadgets: no")]);
    assert_eq!(
        targets(&go("yes to PR #41", &[A, B])),
        [(A, "yes to PR #41")]
    );
    assert_eq!(targets(&go("yes to 17, 23", &[A, B, C])).len(), 2);
}

#[test]
fn a_word_from_one_question_reaches_that_block_and_two_relay_nothing() {
    assert_eq!(
        targets(&go("yes to the merge", &[A, B])),
        [(A, "yes to the merge")]
    );
    let mut two = blocks();
    two[1].question = "Merge the key rotation too?".to_owned();
    let r = route("yes to the merge", &two, &[], &codes(&[A, B]));
    let why = nothing(&r);
    assert!(why.contains("matches more than one block"), "{why}");
    assert!(why.contains(A) && why.contains(B) && why.contains("widgets 23-rotate-keys"));
}

#[test]
fn each_part_gets_only_its_own_words() {
    let r = go("yes to 17, no to 23", &[A, B]);
    assert_eq!(targets(&r), [(A, "yes to 17"), (B, "no to 23")]);
    let r = go("no to 23, and yes to the rest", &[A, B, C]);
    assert_eq!(
        targets(&r),
        [
            (B, "no to 23"),
            (A, "yes to the rest"),
            (C, "yes to the rest")
        ]
    );
}

#[test]
fn unclear_answers_relay_nothing_and_say_why() {
    let why = nothing(&go("yes to the deploy", &[A, C]));
    assert!(why.contains("names no block shown"), "{why}");
    assert!(why.contains("Ask the user which"), "{why}");
    let why = nothing(&go("yes to all, no to 23", &[A, B]));
    assert!(why.contains("both a yes and a no"), "{why}");
    let why = nothing(&go("yes, no to 23", &[A, B]));
    assert!(why.contains("doesn't say which block"), "{why}");
    let why = nothing(&go("yes, build it first", &[A, B]));
    assert!(why.contains("reads like an answer"), "{why}");
    // 17 is open but not in view.
    assert!(nothing(&go("yes to 17", &[B])).contains("names no block shown"));
}

#[test]
fn questions_and_chat_are_never_answers() {
    for chat in [
        "yes to 17?",
        "what's up with gadgets",
        "how is alpha doing",
        "let's talk about the merge",
    ] {
        assert_eq!(go(chat, &[A, B]), Routing::default(), "{chat}");
        assert_eq!(go(chat, &[A]), Routing::default(), "{chat}");
    }
}

#[test]
fn one_block_in_view_takes_a_whole_answer_that_starts_with_an_answer_word() {
    let text = "yes, build the command and approve both drafts";
    assert_eq!(targets(&go(text, &[A])), [(A, text)]);
    assert_eq!(
        targets(&go("no, wait for CI first", &[C])),
        [(C, "no, wait for CI first")]
    );
}

#[test]
fn a_code_anywhere_answers_its_block() {
    assert_eq!(targets(&go(&format!("{A} yes"), &[])), [(A, "yes")]);
    assert_eq!(
        targets(&go(&format!("{A} yes, merge it"), &[])),
        [(A, "yes, merge it")]
    );
    assert_eq!(targets(&go(&format!("okay, {A} yes"), &[])), [(A, "yes")]);
    assert_eq!(targets(&go(&format!("yes to {A}"), &[])), [(A, "yes")]);
    // A code outranks the blocks in view.
    assert_eq!(targets(&go(&format!("{C}: no"), &[A, B])), [(C, "no")]);
}

#[test]
fn several_codes_split_by_part_and_a_no_never_reaches_another_code() {
    let r = go(&format!("{A} yes, {B} no"), &[]);
    assert_eq!(targets(&r), [(A, "yes"), (B, "no")]);
    let r = go(&format!("{A} no, {B} yes, merge it"), &[]);
    assert_eq!(targets(&r), [(A, "no"), (B, "yes, merge it")]);
    let r = go(&format!("yes to {A} and {B}"), &[]);
    assert_eq!(targets(&r), [(A, "yes"), (B, "yes")]);
    let r = go(&format!("{A}, {B}: yes"), &[]);
    assert_eq!(targets(&r), [(A, "yes"), (B, "yes")]);
    let r = go(&format!("yes to {A}, {B}"), &[]);
    assert_eq!(targets(&r), [(A, "yes"), (B, "yes")]);
    // No comma: each code takes the words up to the next (`spaced.rs`).
    let r = go(&format!("{A} yes {B} no"), &[]);
    assert_eq!(targets(&r), [(A, "yes"), (B, "no")]);
    for unclear in [
        format!("{A} yes {B} no {C}"),
        format!("{A} yes, {B}, {C} no"),
        format!("{A} yes, {A} no"),
        format!("{A}, {B}"),
    ] {
        let why = nothing(&go(&unclear, &[]));
        assert!(why.contains("several codes"), "{unclear}: {why}");
    }
}

#[test]
fn unknown_codes_are_reported_and_known_ones_still_answered() {
    let r = go(&format!("{A} yes, z9z9 no"), &[]);
    assert_eq!(targets(&r), [(A, "yes")]);
    assert_eq!(r.unknown, ["z9z9"]);
    let r = go("z9z9 yes", &[A]);
    assert_eq!((r.targets.len(), r.unknown.clone()), (0, codes(&["z9z9"])));
    // The unknown code's words never reach the known one.
    let r = go(&format!("z9z9 approve, {A} no"), &[]);
    assert_eq!(targets(&r), [(A, "no")]);
}

#[test]
fn a_permission_prompt_is_reached_only_by_its_code() {
    for plain in ["yes", "yes to all of it", "yes to everything", "ok"] {
        let r = go(plain, &[A]);
        assert!(r.targets.iter().all(|(c, _)| c != DIALOG), "{plain}: {r:?}");
    }
    assert_eq!(
        targets(&go(&format!("{DIALOG} yes"), &[A])),
        [(DIALOG, "yes")]
    );
}

fn open(code: &str, project: &str) -> OpenBlock {
    OpenBlock {
        code: code.to_owned(),
        project: project.to_owned(),
        task: "01-x".to_owned(),
        at: "2026-12-18T00:00:00Z".to_owned(),
    }
}

#[test]
fn only_blocks_shown_in_the_last_reply_are_in_view() {
    let open = [open(A, "gadgets-api"), open(B, "widgets"), open(C, "alpha")];
    let shown = in_view(&format!("Two need you: {A} (merge) and {B}."), &open);
    assert_eq!(shown, codes(&[A, B]));
    let r = route("yes to all", &blocks(), &[], &shown);
    assert_eq!(targets(&r).len(), 2);
    assert!(r.targets.iter().all(|(c, _)| c != C), "{r:?}");
    // A reply showing no code: every open block is in view.
    assert_eq!(in_view("All good, nothing new.", &open), codes(&[A, B, C]));
    assert_eq!(in_view("", &open), codes(&[A, B, C]));
}

#[test]
fn the_last_reply_is_the_managers_text_since_the_users_last_prompt() {
    use crate::relay::transcript::last_reply_in;
    let lines = [
        r#"{"type":"user","promptId":"p1","message":{"content":"how are things"}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"m4p8 waits on you"}]}}"#,
        r#"{"type":"user","promptId":"p2","message":{"content":"status"}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","input":{"cmd":"z7t2"}}]}}"#,
        r#"{"type":"user","promptId":"p2","toolUseResult":"x","message":{"content":[{"type":"tool_result","content":"m4p8"}]}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"k3f7 needs you"}]}}"#,
        r#"{"type":"user","promptId":"p3","message":{"content":"[crew] needs you [z7t2]: widgets 23"}}"#,
        r#"{"type":"assistant","message":{"content":"z7t2 needs you too"}}"#,
        r#"{"type":"user","promptId":"p9","message":{"content":"yes"}}"#,
        r#"{"type":"assistant","message":{"content":"after"}}"#,
    ]
    .join("\n");
    let reply = last_reply_in(&lines, "p9");
    assert!(reply.contains("k3f7 needs you") && reply.contains("z7t2 needs you too"));
    assert!(!reply.contains("m4p8"), "{reply}");
    assert!(
        !reply.contains("cmd") && !reply.contains("after"),
        "{reply}"
    );
}

#[test]
fn a_code_mentioned_but_not_answered_relays_nothing() {
    // An open code only mentioned relays nothing, and the manager hears why.
    for (chat, why) in [
        (format!("did crew relay {A} yet"), "has no answer word"),
        (format!("what is {A} about?"), "asks a question"),
        (format!("yes, but what about {A}?"), "asks a question"),
        (format!("okay, {A}"), "has no answer word"),
    ] {
        let told = nothing(&go(&chat, &[A, B]));
        assert!(
            told.contains(&format!("{A}: its part {why}")),
            "{chat}: {told}"
        );
    }
    // An unknown code only mentioned is not reported.
    assert_eq!(go("upgrade to h2c4 later", &[A, B]), Routing::default());
    // Words before a code reach nothing; its own part answers it.
    assert_eq!(
        targets(&go(&format!("approve the merge, {A} no"), &[])),
        [(A, "no")]
    );
    // A leading code answers as before, `?` and all; a mention later is not
    // answered.
    assert_eq!(
        targets(&go(&format!("{A} what does B mean?"), &[])),
        [(A, "what does B mean?")]
    );
    let r = go(&format!("{A} yes, what about {B}?"), &[]);
    assert_eq!(targets(&r), [(A, "yes")]);
    let r = go(&format!("{A}, {B}: B"), &[]);
    assert_eq!(targets(&r), [(A, "B"), (B, "B")]);
}

#[test]
fn ok_okay_and_sure_never_answer_on_their_own() {
    for chat in [
        "ok, thanks",
        "ok let me think",
        "sure",
        "okay",
        "Sure thing",
    ] {
        assert_eq!(go(chat, &[A]), Routing::default(), "{chat}");
        assert_eq!(go(chat, &[A, B]), Routing::default(), "{chat}");
    }
    assert_eq!(targets(&go("ok yes", &[A])), [(A, "ok yes")]);
    assert_eq!(targets(&go("ok, do it", &[A])), [(A, "ok, do it")]);
    assert_eq!(
        targets(&go("sure, yes to 17", &[A, B])),
        [(A, "sure, yes to 17")]
    );
}
