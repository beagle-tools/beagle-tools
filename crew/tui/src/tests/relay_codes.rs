//! Codes beside questions (`relay/route/codes.rs`): the `?` rule is per
//! part, so a code answered in its own part relays even when the message
//! around it asks something, and open codes that relay nothing are never
//! silent. Pure routing first, then the hook and its ledger.

use std::collections::BTreeMap;

use super::lead::H;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::code_for;
use crate::relay::context::context;
use crate::relay::hook::Input;
use crate::relay::ledger::{self, Outcome};
use crate::relay::route::{plainly_chat, route, Named, Routing};

const D: &str = "d3v3";
const V: &str = "v8t7";
const G: &str = "g8j6";
const J: &str = "j5n7";

/// The message that relayed nothing (`no_code`), with its codes as `{d}`,
/// `{v}` and `{g}`.
fn live(d: &str, v: &str, g: &str) -> String {
    format!(
        "oaky here is teh problem and i hope this si what is getting solved... u are saying i \
         need to say yes to these codes but idk what these codes are. the leads DONT need me to \
         approve they should just be going, this slows down like crazy. once this project is \
         done will it be better and what i am wanting?\n\n {d} yes, {v} yes, {g} yes"
    )
}

fn block(code: &str, project: &str) -> Named {
    Named {
        code: code.to_owned(),
        project: project.to_owned(),
        task: "01-x".to_owned(),
        question: "Merge it?".to_owned(),
        title: String::new(),
    }
}

/// Routes `prompt` with four blocks open, every one in view.
fn go(prompt: &str) -> Routing {
    let blocks = [
        block(D, "alpha"),
        block(V, "beta"),
        block(G, "gamma"),
        block(J, "delta"),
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

fn problem(r: &Routing) -> String {
    assert_eq!(r.targets, Vec::new(), "{r:?}");
    r.problem.clone().expect("a problem for the manager")
}

#[test]
fn the_live_message_answers_its_three_codes_beside_its_question() {
    let prompt = live(D, V, G);
    assert!(!plainly_chat(&prompt));
    let r = go(&prompt);
    assert_eq!(targets(&r), [(D, "yes"), (V, "yes"), (G, "yes")]);
    assert_eq!((r.unknown.len(), r.problem.clone()), (0, None));
}

#[test]
fn a_question_in_its_own_part_blocks_no_code() {
    let r = go(&format!("can you check the PR? {D} yes"));
    assert_eq!(targets(&r), [(D, "yes")]);
    let r = go(&format!("{D} yes. What's next? {V} no"));
    assert_eq!(targets(&r), [(D, "yes."), (V, "no")]);
    // Words after a question continue nothing.
    let r = go(&format!("thanks, {D} no. Why? merge the rest"));
    assert_eq!(targets(&r), [(D, "no.")]);
}

#[test]
fn a_code_whose_own_part_asks_is_not_answered_and_the_manager_hears_why() {
    let why = problem(&go(&format!("thanks. {D} yes?")));
    assert!(
        why.contains(&format!("{D}: its part asks a question")),
        "{why}"
    );
    let why = problem(&go(&format!("so {D} should I merge?")));
    assert!(why.contains("asks a question"), "{why}");
    let why = problem(&go(&format!("what does {D} do")));
    assert!(
        why.contains(&format!("{D}: its part has no answer word")),
        "{why}"
    );
    // Each open code named, with its own reason.
    let why = problem(&go(&format!("yes please. what is {D}? and {V} too")));
    assert!(
        why.contains(&format!("{D}: its part asks a question")),
        "{why}"
    );
    assert!(
        why.contains(&format!("{V}: its part has no answer word")),
        "{why}"
    );
    // One answered, one only asked about: the answer relays, nothing said.
    let r = go(&format!("ok, {D} yes, should {V} wait?"));
    assert_eq!((targets(&r), r.problem.clone()), (vec![(D, "yes")], None));
}

#[test]
fn several_codes_and_a_leading_code_keep_their_rules() {
    let r = go(&format!("{D} yes, {V} no"));
    assert_eq!(targets(&r), [(D, "yes"), (V, "no")]);
    // A message that starts with its only code answers it, `?` and all.
    assert_eq!(targets(&go(&format!("{D} yes?"))), [(D, "yes?")]);
    assert_eq!(
        targets(&go(&format!("{D} should I merge? Tell me."))),
        [(D, "should I merge? Tell me.")]
    );
    // An unknown code only mentioned is still not reported.
    assert_eq!(go("what is z9z9?"), Routing::default());
}

/// A manager, and four projects each blocked on 01: their codes.
fn hook_setup() -> (H, String, [String; 4]) {
    const AT: &str = "2026-12-21T10:00:00Z";
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let projects = ["alpha", "beta", "gamma", "delta"];
    h.world.borrow_mut().rows = projects
        .iter()
        .map(|p| ScoutRow {
            id: (*p).to_owned(),
            status: "active".to_owned(),
            blocked: vec!["01-x".to_owned()],
            changed: BTreeMap::from([("01-x".to_owned(), AT.to_owned())]),
            ..ScoutRow::default()
        })
        .collect();
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    (h, session, projects.map(|p| code_for(p, "01-x", AT)))
}

#[test]
fn the_hook_notes_the_live_message_as_three_pending_answers() {
    let (h, session, [alpha, beta, gamma, delta]) = hook_setup();
    let prompt = live(&alpha, &beta, &gamma);
    let input = Input {
        session_id: session,
        prompt_id: "p1".to_owned(),
        prompt: prompt.clone(),
    };
    let noted = h
        .run(Actor::Manager, |c| c.note_prompt(&input))
        .unwrap()
        .unwrap();
    let lines: Vec<_> = ledger::read(&h.state())
        .into_iter()
        .map(|e| (e.outcome, e.code, e.answer, e.message))
        .collect();
    let pending = |c: &str| {
        (
            Outcome::Pending,
            Some(c.to_owned()),
            Some("yes".to_owned()),
            Some(prompt.clone()),
        )
    };
    assert_eq!(lines, [pending(&alpha), pending(&beta), pending(&gamma)]);
    assert!(lines.iter().all(|l| l.1.as_deref() != Some(delta.as_str())));
    let told = context(&noted, true).unwrap();
    assert!(
        told.contains(&format!("crew relays \"yes\" to beta 01-x ({beta})")),
        "{told}"
    );
}

#[test]
fn the_hook_records_open_codes_it_cannot_answer_as_unclear() {
    let (h, session, [d, ..]) = hook_setup();
    let input = Input {
        session_id: session,
        prompt_id: "p1".to_owned(),
        prompt: format!("what does {d} do? I don't get it"),
    };
    let noted = h
        .run(Actor::Manager, |c| c.note_prompt(&input))
        .unwrap()
        .unwrap();
    let outcomes: Vec<_> = ledger::read(&h.state())
        .into_iter()
        .map(|e| (e.outcome, e.answer))
        .collect();
    assert_eq!(outcomes, [(Outcome::Unclear, None)]);
    let told = context(&noted, true).unwrap();
    assert!(
        told.contains(&format!("{d}: its part asks a question")),
        "{told}"
    );
}
