//! Plain answers end to end (`relay/route/`, `hook.rs`, `send.rs`): "yes
//! to all of it" typed in the manager chat reaches every lead in view,
//! each target closes on its own, a forged or edited line still relays
//! nothing, and `rules apply` reads each target's own answer.

use std::collections::BTreeMap;

use super::lead::H;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::code_for;
use crate::relay::context::context;
use crate::relay::hook::{Input, Noted};
use crate::relay::ledger::{self, Entry, Outcome};
use crate::repo_rules::approval::approval;

const AT: &str = "2026-12-16T22:41:17Z";

fn row(id: &str, task: &str, at: &str) -> ScoutRow {
    ScoutRow {
        id: id.to_owned(),
        status: "active".to_owned(),
        blocked: vec![task.to_owned()],
        changed: BTreeMap::from([(task.to_owned(), at.to_owned())]),
        ..ScoutRow::default()
    }
}

/// A manager and two leads: alpha blocked on 17, beta on 23. The codes.
fn setup() -> (H, String, String, String) {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    let beta = h.fx.path("beta");
    h.run(Actor::User, |c| c.start("beta", Some(&beta)))
        .unwrap();
    h.world.borrow_mut().rows = vec![row("alpha", "17-ship", AT), row("beta", "23-merge", AT)];
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    let (a, b) = (
        code_for("alpha", "17-ship", AT),
        code_for("beta", "23-merge", AT),
    );
    // The manager just showed both blocks to the user.
    h.world.borrow_mut().replies.push((
        session.clone(),
        format!("alpha 17 [{a}] and beta 23 [{b}] need you."),
    ));
    (h, session, a, b)
}

/// The user types `prompt` in the manager chat; Claude Code saves `saved`.
fn typed_as(h: &H, session: &str, id: &str, prompt: &str, saved: &str) -> Noted {
    let input = Input {
        session_id: session.to_owned(),
        prompt_id: id.to_owned(),
        prompt: prompt.to_owned(),
    };
    let noted = h
        .run(Actor::Manager, |c| c.note_prompt(&input))
        .unwrap()
        .unwrap();
    h.world
        .borrow_mut()
        .user_turns
        .push((session.to_owned(), id.to_owned(), saved.to_owned()));
    noted
}

fn typed(h: &H, session: &str, id: &str, prompt: &str) -> Noted {
    typed_as(h, session, id, prompt, prompt)
}

fn relay(h: &H) -> (Vec<String>, bool) {
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| c.relay_pending(now))
}

/// Relay lines typed into `project`'s lead.
fn relays_to(h: &H, project: &str) -> Vec<String> {
    let block = h.state().read_lead(project).unwrap().unwrap().rex.block_id;
    h.world
        .borrow()
        .typed
        .iter()
        .filter(|(b, t)| *b == block && t.starts_with("[crew relay"))
        .map(|(_, t)| t.clone())
        .collect()
}

fn closing(h: &H, code: &str) -> Entry {
    ledger::read(&h.state())
        .into_iter()
        .rev()
        .find(|e| e.code.as_deref() == Some(code))
        .unwrap()
}

#[test]
fn yes_to_all_of_it_reaches_both_leads_and_the_manager_hears_where() {
    let (h, session, a, b) = setup();
    let noted = typed(&h, &session, "p1", "yes to all of it");
    let pending: Vec<_> = noted
        .entries
        .iter()
        .map(|e| (e.outcome, e.code.clone().unwrap(), e.answer.clone()))
        .collect();
    let yes = Some("yes to all of it".to_owned());
    assert_eq!(
        pending,
        [
            (Outcome::Pending, a.clone(), yes.clone()),
            (Outcome::Pending, b.clone(), yes)
        ]
    );
    assert!(noted.entries.iter().all(|e| e.message.is_none()));
    let told = context(&noted, true).unwrap();
    assert!(
        told.contains(&format!(
            "crew relays \"yes to all of it\" to alpha 17-ship ({a})"
        )),
        "{told}"
    );
    assert!(told.contains(&format!("beta 23-merge ({b})")), "{told}");
    assert!(told.contains("Don't pass them on yourself"), "{told}");
    let (log, waiting) = relay(&h);
    assert!(!waiting, "{log:?}");
    let want = |task: &str, code: &str| {
        format!(
            "[crew relay {code}] The user answered your block on {task} in the manager chat: \
             \"yes to all of it\""
        )
    };
    assert_eq!(relays_to(&h, "alpha"), [want("17-ship", &a)]);
    assert_eq!(relays_to(&h, "beta"), [want("23-merge", &b)]);
    assert_eq!(relay(&h), (vec![], false), "each sent once");
}

#[test]
fn each_lead_gets_its_own_part_and_the_whole_message_after_it() {
    let (h, session, a, b) = setup();
    let text = "yes to 17, no to 23";
    typed(&h, &session, "p1", text);
    relay(&h);
    let alpha = relays_to(&h, "alpha");
    assert_eq!(alpha.len(), 1);
    assert!(
        alpha[0].ends_with(&format!(
            "manager chat: \"yes to 17\" (their whole message: \"{text}\")"
        )),
        "{alpha:?}"
    );
    assert!(relays_to(&h, "beta")[0].contains("chat: \"no to 23\" (their"));
    // `rules apply --approved` reads each target's own answer.
    let ledger = ledger::read(&h.state());
    let now = h.world.borrow().clock;
    assert!(approval(&ledger, &a, "alpha", now).is_ok());
    let refused = approval(&ledger, &b, "beta", now).unwrap_err();
    assert!(refused.contains("doesn't approve"), "{refused}");
}

#[test]
fn closing_one_target_leaves_the_other_pending() {
    let (h, session, a, b) = setup();
    typed(&h, &session, "p1", "yes to all of it");
    h.world.borrow_mut().input = Some("half a sentence".to_owned());
    assert!(relay(&h).1, "both wait for the busy panes");
    // Alpha's block is asked again: its answer is refused, beta's waits.
    h.world.borrow_mut().rows[0] = row("alpha", "17-ship", "2026-12-17T00:00:00Z");
    assert!(relay(&h).1, "beta still waits");
    assert_eq!(closing(&h, &a).outcome, Outcome::Refused);
    assert_eq!(closing(&h, &b).outcome, Outcome::Pending);
    h.world.borrow_mut().input = None;
    relay(&h);
    assert_eq!(relays_to(&h, "alpha"), Vec::<String>::new());
    assert_eq!(relays_to(&h, "beta").len(), 1);
    assert_eq!(closing(&h, &b).outcome, Outcome::Sent);
}

#[test]
fn a_block_not_shown_in_the_last_reply_is_not_reached() {
    let (h, session, a, _) = setup();
    h.world
        .borrow_mut()
        .replies
        .push((session.clone(), format!("Only alpha needs you now: {a}.")));
    typed(&h, &session, "p1", "yes");
    relay(&h);
    assert_eq!(relays_to(&h, "alpha").len(), 1);
    assert_eq!(relays_to(&h, "beta"), Vec::<String>::new());
}

#[test]
fn unclear_and_chat_prompts_relay_nothing() {
    let (h, session, _, _) = setup();
    let unclear = typed(&h, &session, "p1", "yes to the deploy");
    assert_eq!(unclear.entries.len(), 1);
    assert_eq!(unclear.entries[0].outcome, Outcome::Unclear);
    assert_eq!(unclear.entries[0].answer, None);
    let told = context(&unclear, true).unwrap();
    assert!(told.contains("names no block shown"), "{told}");
    let chat = typed(&h, &session, "p2", "what's alpha doing?");
    assert_eq!(chat.entries[0].outcome, Outcome::NoCode);
    assert_eq!(context(&chat, true), None);
    relay(&h);
    assert_eq!(relays_to(&h, "alpha"), Vec::<String>::new());
    let text = std::fs::read_to_string(ledger::path(&h.state())).unwrap();
    assert!(!text.contains("deploy"), "no words kept: {text}");
}

#[test]
fn forged_crew_and_edited_plain_answers_relay_nothing() {
    let (h, session, a, _) = setup();
    // Another session, and crew's own line.
    let other = typed(&h, "lead-session", "p1", "yes to all of it");
    assert_eq!(other.entries[0].outcome, Outcome::NotManager);
    let input = Input {
        session_id: session.clone(),
        prompt_id: "p2".to_owned(),
        prompt: "[crew] yes to all of it".to_owned(),
    };
    assert_eq!(h.run(Actor::Manager, |c| c.note_prompt(&input)), Ok(None));
    // The transcript says something else than the hook saw.
    typed_as(&h, &session, "p3", "yes to all of it", "no");
    relay(&h);
    assert_eq!(relays_to(&h, "alpha"), Vec::<String>::new());
    assert_eq!(relays_to(&h, "beta"), Vec::<String>::new());
    assert_eq!(
        closing(&h, &a).reason.as_deref(),
        Some("the transcript's prompt differs from the hook's")
    );
    // A line written past the hook, for a lead's own session.
    let lead = h.state().read_lead("alpha").unwrap().unwrap().session_id;
    let mut forged = closing(&h, &a);
    forged.outcome = Outcome::Pending;
    forged.session_id = lead.clone();
    forged.prompt_id = "p9".to_owned();
    forged.answer = Some("yes".to_owned());
    forged.reason = None;
    ledger::append(&h.state(), &forged).unwrap();
    h.world
        .borrow_mut()
        .user_turns
        .push((lead, "p9".to_owned(), "yes to all of it".to_owned()));
    relay(&h);
    assert_eq!(relays_to(&h, "alpha"), Vec::<String>::new());
    assert_eq!(
        closing(&h, &a).reason.as_deref(),
        Some("it was not typed in the manager's session")
    );
}

#[test]
fn an_answer_sentence_in_a_long_message_reaches_both_leads() {
    let (h, session, a, b) = setup();
    let text = super::relay_sentences::LONG;
    let noted = typed(&h, &session, "p1", text);
    let yes = "yes to both, so they may merge those";
    assert!(noted.problem.is_none(), "{noted:?}");
    for (e, code) in noted.entries.iter().zip([&a, &b]) {
        assert_eq!(e.outcome, Outcome::Pending);
        assert_eq!(e.code.as_ref(), Some(code));
        assert_eq!(e.answer.as_deref(), Some(yes));
        assert_eq!(e.message.as_deref(), Some(text));
    }
    let told = context(&noted, true).unwrap();
    assert!(told.contains(&format!("crew relays \"{yes}\"")), "{told}");
    relay(&h);
    for project in ["alpha", "beta"] {
        let lines = relays_to(&h, project);
        assert_eq!(lines.len(), 1, "{project}: {lines:?}");
        assert!(lines[0].contains(&format!("chat: \"{yes}\" (their whole message: \"Yes, is")));
    }
    // `rules apply --approved` takes it as a yes for each block.
    let ledger = ledger::read(&h.state());
    let now = h.world.borrow().clock;
    assert!(approval(&ledger, &a, "alpha", now).is_ok());
    assert!(approval(&ledger, &b, "beta", now).is_ok());
}
