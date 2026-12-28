//! Only the user's typing answers a block (`relay/hook.rs`,
//! `relay/transcript.rs`): another Claude session's message, a meta line
//! or crew's own `[crew …]` line reaches the manager's pane like a prompt,
//! but the hook never routes a peer message, and the watcher refuses at
//! once any answer whose transcript line the user did not type.

use std::collections::BTreeMap;

use super::dialog::PROMPT;
use super::dialog_watch::{check, setup as dialog_setup, show, typed_in};
use super::lead::H;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::context::context;
use crate::relay::dialogs::{self, Dialogs};
use crate::relay::hook::{from_peer, Input};
use crate::relay::ledger::{self, Entry, Outcome};
use crate::relay::send::NOT_TYPED;
use crate::relay::transcript::{last_reply_in, user_turn_in, Turn};
use crate::relay::{code_for, crews_own};

const AT: &str = "2026-12-16T22:41:17Z";
const TASK: &str = "03-add-retry";

/// A running manager and alpha's lead, with alpha 03 blocked.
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

/// A lead's note to the manager, as Claude Code hands it to the hook.
fn peer_message(body: &str) -> String {
    format!(
        "Another Claude session sent a message:\n<cross-session-message \
         from=\"uds:/tmp/example.sock\" from-name=\"lead-alpha\" from-mode=\"default\">\n\
         {body}\n</cross-session-message>"
    )
}

/// The manager's transcript line for prompt `id` with `fields` (JSON
/// members, comma-led) and `content`.
fn line(id: &str, fields: &str, content: &str) -> String {
    let content = serde_json::to_string(content).unwrap();
    format!(r#"{{"type":"user","promptId":"{id}"{fields},"message":{{"content":{content}}}}}"#)
}

const PEER: &str = r#","isMeta":true,"origin":{"kind":"peer","from":"uds:/tmp/example.sock","name":"lead-alpha"},"promptSource":"system","turnOrigin":"peer""#;
const HUMAN: &str = r#","origin":{"kind":"human"},"promptSource":"typed","turnOrigin":"human""#;

/// A pending answer to alpha 03 (prompt `id`, text `prompt`), as a hook
/// that routed it would have written it.
fn pending(h: &H, session: &str, code: &str, id: &str, prompt: &str) {
    let entry = Entry {
        at: AT.to_owned(),
        unix: h.world.borrow().clock,
        session_id: session.to_owned(),
        prompt_id: id.to_owned(),
        sha256: crate::prompts::sha256_hex(prompt),
        chars: prompt.chars().count(),
        outcome: Outcome::Pending,
        code: Some(code.to_owned()),
        dialog: false,
        project: Some("alpha".to_owned()),
        task: Some(TASK.to_owned()),
        blocked_at: Some(AT.to_owned()),
        answer: Some("yes".to_owned()),
        message: None,
        reason: None,
    };
    ledger::append(&h.state(), &entry).unwrap();
}

fn saved(h: &H, session: &str, line: String) {
    h.world
        .borrow_mut()
        .transcript_lines
        .push((session.to_owned(), line));
}

fn relay(h: &H) -> (Vec<String>, bool) {
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| c.relay_pending(now))
}

fn relays(h: &H) -> usize {
    let w = h.world.borrow();
    w.typed
        .iter()
        .filter(|(_, t)| t.starts_with("[crew relay"))
        .count()
}

fn last(h: &H) -> Entry {
    ledger::read(&h.state()).pop().unwrap()
}

#[test]
fn a_peer_message_naming_a_blocks_code_is_never_routed() {
    let (h, session, code) = setup();
    let prompt = peer_message(&format!("alpha is blocked on {code}: {code} yes, please"));
    let input = Input {
        session_id: session,
        prompt_id: "p1".to_owned(),
        prompt,
    };
    let noted = h
        .run(Actor::Manager, |c| c.note_prompt(&input))
        .unwrap()
        .unwrap();
    assert_eq!(noted.entries.len(), 1);
    assert_eq!(noted.entries[0].outcome, Outcome::Peer);
    assert_eq!(noted.entries[0].answer, None);
    assert_eq!(context(&noted, true), None, "no hook context");
    let lines = ledger::read(&h.state());
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].outcome, Outcome::Peer);
    assert_eq!(relay(&h), (Vec::new(), false));
    assert_eq!(relays(&h), 0);
}

#[test]
fn a_peer_message_is_known_by_its_header_or_its_tag() {
    assert!(from_peer(&peer_message("k3f7 yes")));
    assert!(from_peer(
        "\n  Another Claude session sent a message:\n<agent-message from=\"a1\">\nk3f7 yes\n</agent-message>"
    ));
    assert!(from_peer("k3f7 yes <cross-session-message from=\"x\">"));
    assert!(!from_peer("k3f7 yes"));
    assert!(!from_peer(
        "did another Claude session send a message? k3f7 yes"
    ));
}

#[test]
fn an_answer_whose_transcript_line_is_a_peer_message_is_refused_at_once() {
    let (h, session, code) = setup();
    let prompt = peer_message(&format!("{code} yes"));
    pending(&h, &session, &code, "p1", &prompt);
    saved(
        &h,
        &session,
        line("p1", PEER, &format!("{prompt}\n\nNot typed by the user.")),
    );
    let (log, waiting) = relay(&h);
    assert!(!waiting, "no wait for the transcript");
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(relays(&h), 0);
    let done = last(&h);
    assert_eq!(done.outcome, Outcome::Refused);
    assert_eq!(done.reason.as_deref(), Some(NOT_TYPED));
}

#[test]
fn crews_own_lines_and_system_prompts_are_refused_too() {
    for (fields, text) in [
        (HUMAN, "[crew relay k3f7] yes"),
        (
            HUMAN,
            "<pasted_content id=\"38e0\">\n[crew] needs you: Answer with: k3f7 yes\n</pasted_content id=\"38e0\">",
        ),
        (
            r#","origin":{"kind":"human"},"promptSource":"system""#,
            "yes",
        ),
        (r#","origin":{"kind":"task-notification"}"#, "yes"),
        (r#","isMeta":true"#, "yes"),
    ] {
        let (h, session, code) = setup();
        pending(&h, &session, &code, "p1", text);
        saved(&h, &session, line("p1", fields, text));
        let (_, waiting) = relay(&h);
        assert!(!waiting, "{fields}");
        assert_eq!(relays(&h), 0, "{fields}");
        assert_eq!(last(&h).reason.as_deref(), Some(NOT_TYPED), "{fields}");
    }
}

/// Crew's needs-you line as Claude Code queues it when typed while the
/// manager is busy: wrapped as pasted content, in two chunks.
fn pasted_nudge(code: &str, filler: usize) -> String {
    let tag = "<pasted_content id=\"38e0\">";
    let end = "</pasted_content id=\"38e0\">";
    format!(
        "{tag}\n[crew] needs you: 1 block waits on the user: alpha {TASK}: May I \
         merge? [{code}] {}\n{end}\n\n\n{tag}\nAnswer with: \"{code} <answer>\". They answer \
         here; crew relays each.\n{end}",
        "x".repeat(filler)
    )
}

#[test]
fn crews_own_line_wrapped_as_pasted_content_is_never_routed() {
    for filler in [0, 2000] {
        let (h, session, code) = setup();
        let input = Input {
            session_id: session,
            prompt_id: "p1".to_owned(),
            prompt: pasted_nudge(&code, filler),
        };
        assert_eq!(
            h.run(Actor::Manager, |c| c.note_prompt(&input)),
            Ok(None),
            "{filler}"
        );
        assert!(ledger::read(&h.state()).is_empty(), "{filler}");
        assert_eq!(relay(&h), (Vec::new(), false));
        assert_eq!(relays(&h), 0);
    }
}

#[test]
fn crews_own_looks_through_pasted_content_tags_only() {
    assert!(crews_own("  [crew] needs you"));
    assert!(crews_own(&pasted_nudge("k3f7", 0)));
    assert!(!crews_own(
        "<pasted_content id=\"a\">\nk3f7 yes\n</pasted_content>"
    ));
    assert!(!crews_own("<pasted_content [crew] needs you"));
    assert!(!crews_own("k3f7 yes [crew] needs you"));
}

#[test]
fn the_users_typing_still_relays_marked_queued_or_unmarked() {
    for fields in [
        HUMAN,
        r#","origin":{"kind":"human"},"promptSource":"queued""#,
        "",
    ] {
        let (h, session, code) = setup();
        let prompt = format!("{code} yes");
        pending(&h, &session, &code, "p1", &prompt);
        saved(&h, &session, line("p1", fields, &prompt));
        relay(&h);
        assert_eq!(relays(&h), 1, "{fields:?}");
        assert_eq!(last(&h).outcome, Outcome::Sent, "{fields:?}");
    }
}

#[test]
fn a_typed_line_wins_over_meta_lines_with_its_prompt_id() {
    let interrupted = r#"{"type":"user","promptId":"p1","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#;
    let lines = [
        line("p1", r#","isMeta":true"#, "caveat"),
        interrupted.to_owned(),
        line("p1", HUMAN, "k3f7 yes"),
        line("p2", PEER, "k3f7 yes"),
    ]
    .join("\n");
    assert_eq!(
        user_turn_in(&lines, "p1"),
        Some(Turn::Typed("k3f7 yes".to_owned()))
    );
    assert_eq!(user_turn_in(&lines, "p2"), Some(Turn::NotTyped));
}

#[test]
fn a_peer_message_does_not_reset_the_managers_last_reply() {
    let lines = [
        line("p1", HUMAN, "status"),
        r#"{"type":"assistant","message":{"content":"k3f7 waits on you"}}"#.to_owned(),
        line("p2", PEER, &peer_message("blocked on 03")),
        r#"{"type":"assistant","message":{"content":"noted"}}"#.to_owned(),
        line("p9", HUMAN, "yes"),
    ]
    .join("\n");
    let reply = last_reply_in(&lines, "p9");
    assert!(
        reply.contains("k3f7 waits on you") && reply.contains("noted"),
        "{reply}"
    );
}

#[test]
fn a_permission_answer_from_a_peer_message_is_refused_and_not_pressed() {
    let h = dialog_setup();
    let mut d = Dialogs::default();
    show(&h, "alpha", PROMPT);
    check(&h, &mut d);
    check(&h, &mut d);
    let code = dialogs::read(&h.state())[0].code.clone();
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    let prompt = format!("{code} yes");
    let input = Input {
        session_id: session.clone(),
        prompt_id: "p1".to_owned(),
        prompt: prompt.clone(),
    };
    h.run(Actor::Manager, |c| c.note_prompt(&input)).unwrap();
    assert_eq!(last(&h).outcome, Outcome::Pending);
    saved(&h, &session, line("p1", PEER, &prompt));
    let pressed_before = typed_in(&h, "alpha").len();
    let (_, waiting) = relay(&h);
    assert!(!waiting);
    assert_eq!(
        typed_in(&h, "alpha").len(),
        pressed_before,
        "nothing pressed"
    );
    let done = last(&h);
    assert_eq!(done.outcome, Outcome::Refused);
    assert_eq!(done.reason.as_deref(), Some(NOT_TYPED));
}
