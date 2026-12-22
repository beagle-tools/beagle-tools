//! The relay's second half (`relay/send.rs`): a coded answer the hook
//! noted reaches its lead's pane once, and only when Claude Code saved it
//! as typed, the block is still open and the lead is free.

use std::collections::BTreeMap;

use super::lead::H;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::context::context;
use crate::relay::hook::{Input, Noted};
use crate::relay::ledger::{self, Entry, Outcome};
use crate::relay::send::{relay_line, WAIT_BUSY, WAIT_LEAD, WAIT_TRANSCRIPT};
use crate::relay::{cli, code_for};

const AT: &str = "2026-12-16T22:41:17Z";
const TASK: &str = "03-add-retry";

/// A running manager and alpha's lead, with alpha 03 blocked.
fn setup() -> (H, String, String) {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    block_at(&h, AT);
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    (h, session, code_for("alpha", TASK, AT))
}

fn block_at(h: &H, at: &str) {
    h.world.borrow_mut().rows = vec![ScoutRow {
        id: "alpha".to_owned(),
        status: "active".to_owned(),
        blocked: vec![TASK.to_owned()],
        changed: BTreeMap::from([(TASK.to_owned(), at.to_owned())]),
        ..ScoutRow::default()
    }];
}

/// The user types `prompt` (prompt id `id`) in the manager chat: the hook
/// notes it, and Claude Code saves it to the transcript unless `saved` is
/// false.
fn type_in_manager(h: &H, session: &str, id: &str, prompt: &str, saved: bool) -> Noted {
    let input = Input {
        session_id: session.to_owned(),
        prompt_id: id.to_owned(),
        prompt: prompt.to_owned(),
    };
    let entry = h
        .run(Actor::Manager, |c| c.note_prompt(&input))
        .unwrap()
        .unwrap();
    if saved {
        h.world.borrow_mut().user_turns.push((
            session.to_owned(),
            id.to_owned(),
            prompt.to_owned(),
        ));
    }
    entry
}

fn relay(h: &H) -> (Vec<String>, bool) {
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| c.relay_pending(now))
}

fn typed_relays(h: &H) -> Vec<String> {
    h.world
        .borrow()
        .typed
        .iter()
        .filter(|(_, t)| t.starts_with("[crew relay"))
        .map(|(_, t)| t.clone())
        .collect()
}

fn last(h: &H) -> Entry {
    ledger::read(&h.state()).pop().unwrap()
}

#[test]
fn a_coded_answer_reaches_its_lead_once_with_the_exact_words() {
    let (h, session, code) = setup();
    let noted = type_in_manager(&h, &session, "p1", &format!("{code} yes, merge it"), true);
    let e = &noted.entries[0];
    let (log, waiting) = relay(&h);
    assert!(!waiting, "{log:?}");
    assert_eq!(typed_relays(&h), [relay_line(e)]);
    assert_eq!(
        relay_line(e),
        format!(
            "[crew relay {code}] The user answered your block on {TASK} in the manager chat: \
             \"yes, merge it\""
        )
    );
    let sent = last(&h);
    assert_eq!(sent.outcome, Outcome::Sent);
    assert_eq!(sent.answer.as_deref(), Some("yes, merge it"));
    let told = h
        .world
        .borrow()
        .typed
        .iter()
        .any(|(_, t)| t.starts_with("[crew] relayed"));
    assert!(told, "the manager is told");
    // Running again sends nothing more.
    assert_eq!(relay(&h), (vec![], false));
    assert_eq!(typed_relays(&h).len(), 1);
    // A second answer with the same code is refused.
    type_in_manager(&h, &session, "p2", &format!("{code} no, wait"), true);
    relay(&h);
    assert_eq!(typed_relays(&h).len(), 1);
    let again = last(&h);
    assert_eq!(again.outcome, Outcome::Refused);
    assert_eq!(again.reason.as_deref(), Some("its code was already used"));
    let audit = std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap();
    assert!(audit.contains("\"relay.sent\"") && audit.contains("\"relay.refused\""));
    assert!(!audit.contains("merge it"), "no words in the audit");
}

#[test]
fn a_prompt_never_saved_as_typed_waits_then_is_refused() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} yes"), false);
    assert!(relay(&h).1, "waits for the transcript");
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    h.world.borrow_mut().clock += WAIT_TRANSCRIPT + 1;
    relay(&h);
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("the prompt never reached the manager's transcript")
    );
}

#[test]
fn a_transcript_with_other_words_is_refused() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} yes"), false);
    h.world
        .borrow_mut()
        .user_turns
        .push((session.clone(), "p1".to_owned(), format!("{code} no")));
    relay(&h);
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("the transcript's prompt differs from the hook's")
    );
}

#[test]
fn an_answer_to_a_block_that_ended_or_was_reblocked_is_refused() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} yes"), true);
    block_at(&h, "2026-12-16T23:00:00Z");
    relay(&h);
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("the block is no longer open")
    );
}

/// Alpha's lead's input box holds `text` (`None`: empty); the manager's
/// stays empty.
fn lead_input(h: &H, text: Option<&str>) {
    let block = h.state().read_lead("alpha").unwrap().unwrap().rex.block_id;
    let mut w = h.world.borrow_mut();
    match text {
        Some(t) => w.screens.insert(block, format!("❯ {t}")),
        None => w.screens.remove(&block),
    };
}

fn queued_lines(h: &H) -> Vec<String> {
    h.world
        .borrow()
        .typed
        .iter()
        .filter(|(_, t)| t.starts_with("[crew] queued"))
        .map(|(_, t)| t.clone())
        .collect()
}

#[test]
fn a_busy_lead_keeps_the_answer_until_its_box_is_empty() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} B"), true);
    lead_input(&h, Some("half a sentence"));
    assert!(relay(&h).1, "waits while the lead's input box is busy");
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    assert_eq!(queued_lines(&h), Vec::<String>::new(), "not yet told");
    // Past WAIT_LEAD: still pending, and the manager is told once, even
    // by a watcher started again (each round builds crew from the state).
    h.world.borrow_mut().clock += WAIT_LEAD + 1;
    assert!(relay(&h).1);
    assert!(relay(&h).1);
    h.world.borrow_mut().clock += 3600;
    assert!(relay(&h).1);
    assert_eq!(
        queued_lines(&h),
        [format!(
            "[crew] queued {code}: alpha {TASK} is busy; crew gives it the user's answer as soon \
             as it is free. Nothing for the user to do."
        )]
    );
    assert_eq!(last(&h).outcome, Outcome::Queued);
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    // The box empties: sent once, and the ledger closes it.
    lead_input(&h, None);
    assert!(!relay(&h).1);
    assert_eq!(typed_relays(&h).len(), 1, "sent once the box is empty");
    assert_eq!(last(&h).outcome, Outcome::Sent);
    assert_eq!(relay(&h), (vec![], false));
    assert_eq!(queued_lines(&h).len(), 1);
}

#[test]
fn a_busy_manager_hears_the_queued_line_later() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} B"), true);
    lead_input(&h, Some("typing"));
    h.world.borrow_mut().clock += WAIT_LEAD + 1;
    let manager = h.state().read_manager().unwrap().unwrap().rex.block_id;
    h.world
        .borrow_mut()
        .screens
        .insert(manager.clone(), "❯ the user's draft".to_owned());
    relay(&h);
    assert_eq!(queued_lines(&h), Vec::<String>::new(), "never over a draft");
    assert_eq!(last(&h).outcome, Outcome::Pending);
    h.world.borrow_mut().screens.remove(&manager);
    relay(&h);
    relay(&h);
    assert_eq!(queued_lines(&h).len(), 1);
}

#[test]
fn a_queued_answer_is_refused_when_its_block_ends_or_its_lead_stops() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} B"), true);
    lead_input(&h, Some("typing"));
    h.world.borrow_mut().clock += WAIT_LEAD + 1;
    relay(&h);
    block_at(&h, "2026-12-17T09:00:00Z");
    assert!(!relay(&h).1);
    assert_eq!(last(&h).outcome, Outcome::Refused);
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("the block is no longer open")
    );

    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} B"), true);
    lead_input(&h, Some("typing"));
    h.world.borrow_mut().clock += WAIT_LEAD + 1;
    relay(&h);
    let pid = h.state().read_lead("alpha").unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    assert!(!relay(&h).1);
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("alpha's lead is not running (`beagle crew lead alpha`)")
    );
    assert_eq!(typed_relays(&h), Vec::<String>::new());
}

#[test]
fn an_answer_waits_at_most_a_day_for_a_busy_lead() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} B"), true);
    lead_input(&h, Some("typing"));
    h.world.borrow_mut().clock += WAIT_BUSY;
    assert!(relay(&h).1, "still waiting at exactly a day");
    h.world.borrow_mut().clock += 1;
    assert!(!relay(&h).1);
    assert_eq!(last(&h).outcome, Outcome::Refused);
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("it waited 24 h for alpha's lead to be free")
    );
    assert_eq!(typed_relays(&h), Vec::<String>::new());
}

#[test]
fn a_dim_suggestion_in_the_leads_box_does_not_hold_the_answer() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} B"), true);
    let block = h.state().read_lead("alpha").unwrap().unwrap().rex.block_id;
    let mut w = h.world.borrow_mut();
    // Text drops the styling: Claude Code's suggestion reads as typed.
    w.screens
        .insert(block.clone(), "❯ check the audit".to_owned());
    w.vt_screens.insert(
        block,
        "❯\u{a0}\x1b[0m\x1b[7mc\x1b[0m\x1b[2mheck\x1b[1Cthe\x1b[1Caudit\x1b[0m\r\n".to_owned(),
    );
    drop(w);
    let (log, waiting) = relay(&h);
    assert!(!waiting, "{log:?}");
    assert_eq!(typed_relays(&h).len(), 1, "sent over the suggestion");
    assert_eq!(last(&h).outcome, Outcome::Sent);
}

#[test]
fn a_dead_lead_is_refused_with_how_to_resume_it() {
    let (h, session, code) = setup();
    let pid = h.state().read_lead("alpha").unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    type_in_manager(&h, &session, "p1", &format!("{code} yes"), true);
    relay(&h);
    assert_eq!(typed_relays(&h), Vec::<String>::new());
    assert_eq!(
        last(&h).reason.as_deref(),
        Some("alpha's lead is not running (`beagle crew lead alpha`)")
    );
}

#[test]
fn relay_check_shows_each_answer_and_its_outcome() {
    let (h, session, code) = setup();
    type_in_manager(&h, &session, "p1", &format!("{code} yes"), true);
    relay(&h);
    let mut out = Vec::new();
    assert!(cli::check(&h.state(), &code, &mut out));
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(
        lines[0].contains(" pending alpha 03-add-retry sha256="),
        "{text}"
    );
    assert!(
        lines[0].ends_with(char::is_alphanumeric),
        "no words while pending: {text}"
    );
    assert!(lines[1].contains(" sent alpha 03-add-retry") && lines[1].ends_with(": \"yes\""));
    let mut none = Vec::new();
    assert!(!cli::check(&h.state(), "z9z9", &mut none));
}

#[test]
fn the_manager_is_told_what_the_hook_did() {
    let (h, session, code) = setup();
    let e = type_in_manager(&h, &session, "p1", &format!("{code} yes"), true);
    let told = context(&e, true).unwrap();
    assert!(told.contains("Don't pass them on yourself"), "{told}");
    assert!(context(&e, false).unwrap().contains("watcher"));
    let stale = type_in_manager(&h, &session, "p2", "z9z9 yes", true);
    assert!(context(&stale, true)
        .unwrap()
        .contains("not the code of any open block"));
    let plain = type_in_manager(&h, &session, "p3", "how is alpha?", true);
    assert_eq!(context(&plain, true), None);
}

#[test]
fn the_needs_you_line_carries_the_code_and_leads_may_check_relays() {
    let (h, _, code) = setup();
    let mut ny = crate::watch::needs_you::NeedsYou::default();
    let event = super::needs_you::blocked("alpha", TASK, AT, "merge?");
    ny.note(&event, &["alpha".to_owned()].into(), 0);
    let leads = ["alpha".to_owned()].into();
    let line = h.run(Actor::Watcher, |c| ny.line(c, &leads)).unwrap();
    assert!(
        line.contains(&format!("new: alpha {TASK}: merge? [{code}]")),
        "{line}"
    );
    assert!(
        line.contains(&format!("\"Answer with: {code} <answer>\"")),
        "{line}"
    );
    assert!(line.contains("in plain words or with the codes"), "{line}");
    assert!(crate::rules::LEAD_ALLOW.contains(&"Bash(beagle crew relay check:*)"));
}
