//! A piece of crew's own line is never the user's answer (`relay/typed.rs`,
//! `hook.rs`): a line typed into the manager just as its turn starts can
//! reach the hook with its head cut off (no `[crew` left), and it must not
//! route even when it holds a code and an answer word.

use std::collections::BTreeMap;

use super::lead::H;
use crate::lead::manager::Told;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::code_for;
use crate::relay::hook::{Input, Noted};
use crate::relay::ledger::{self, Outcome};
use crate::relay::typed::WINDOW;

const AT: &str = "2026-12-16T22:41:17Z";
const TASK: &str = "17-ship";

/// A running manager and alpha's lead, with alpha 17 blocked. Its code.
fn setup() -> (H, String, String) {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    h.world.borrow_mut().rows = vec![ScoutRow {
        id: "alpha".to_owned(),
        status: "active".to_owned(),
        blocked: vec![TASK.to_owned()],
        changed: BTreeMap::from([(TASK.to_owned(), AT.to_owned())]),
        ..ScoutRow::default()
    }];
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    (h, session, code_for("alpha", TASK, AT))
}

/// Crew's batched line naming alpha's block, whose question (a lead's
/// words) holds the code and a yes.
fn needs_you(code: &str) -> String {
    format!(
        "[crew] needs you: alpha {TASK} \"Ship it\": Lead asks: {code} yes, the merge is \
         green and every check passed [{code}]. Ask the user once, in one message."
    )
}

fn tell(h: &H, line: &str) -> Told {
    let mut out = Vec::new();
    h.run(Actor::Watcher, |c| {
        c.tell_manager_text("needs_you", line, 2000, &mut out)
    })
}

fn prompt(h: &H, session: &str, id: &str, text: &str) -> Option<Noted> {
    let input = Input {
        session_id: session.to_owned(),
        prompt_id: id.to_owned(),
        prompt: text.to_owned(),
    };
    h.run(Actor::Manager, |c| c.note_prompt(&input)).unwrap()
}

/// The line's tail, as Claude Code queued it: cut mid-word.
fn tail(code: &str) -> String {
    let line = needs_you(code);
    let at = line.find("sks: ").unwrap();
    line[at..].to_owned()
}

#[test]
fn the_cut_tail_routes_when_the_user_types_it() {
    let (h, session, code) = setup();
    let noted = prompt(&h, &session, "p1", &tail(&code)).unwrap();
    assert!(
        noted.entries.iter().any(|e| e.outcome == Outcome::Pending),
        "{:?}",
        noted.entries
    );
}

#[test]
fn a_cut_piece_of_crews_line_is_never_routed() {
    let (h, session, code) = setup();
    assert_eq!(tell(&h, &needs_you(&code)), Told::Sent);
    assert_eq!(prompt(&h, &session, "p1", &tail(&code)), None);
    let wrapped = format!("<pasted_content id=\"a1\">{}</pasted_content>", tail(&code));
    assert_eq!(prompt(&h, &session, "p2", &wrapped), None);
    assert_eq!(ledger::read(&h.state()).len(), 0);
    let now = h.world.borrow().clock;
    assert_eq!(
        h.run(Actor::Watcher, |c| c.relay_pending(now)).0,
        Vec::<String>::new()
    );
}

#[test]
fn the_users_short_answer_still_routes() {
    let (h, session, code) = setup();
    tell(&h, &needs_you(&code));
    let noted = prompt(&h, &session, "p1", &format!("{code} yes")).unwrap();
    assert_eq!(noted.entries[0].outcome, Outcome::Pending);
}

#[test]
fn a_line_older_than_the_window_is_forgotten() {
    let (h, session, code) = setup();
    tell(&h, &needs_you(&code));
    h.world.borrow_mut().clock += WINDOW + 1;
    let noted = prompt(&h, &session, "p1", &tail(&code)).unwrap();
    assert!(noted.entries.iter().any(|e| e.outcome == Outcome::Pending));
}

#[test]
fn a_line_typed_into_a_lead_is_not_noted() {
    let (h, session, code) = setup();
    let rec = h.state().read_lead("alpha").unwrap().unwrap();
    let mut out = Vec::new();
    h.run(Actor::Watcher, |c| {
        c.type_text(&rec, "relay", &needs_you(&code), 2000, &mut out)
    });
    assert!(prompt(&h, &session, "p1", &tail(&code)).is_some());
}
