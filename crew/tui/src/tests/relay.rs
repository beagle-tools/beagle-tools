//! Block codes and the manager's prompt hook (`relay/`): codes from scout's
//! blocks, the hook on the manager's command line, and the ledger line
//! each prompt leaves.

use std::collections::BTreeMap;

use super::lead::H;
use crate::fakes::flag;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::hook::{settings_json, Input};
use crate::relay::ledger::{self, Outcome};
use crate::relay::{answer, code_for, leading_code, open_blocks};

const AT: &str = "2026-12-16T22:41:17Z";

fn row(id: &str, blocked: &[&str], status: &str) -> ScoutRow {
    ScoutRow {
        id: id.to_owned(),
        status: status.to_owned(),
        blocked: blocked.iter().map(|t| (*t).to_owned()).collect(),
        changed: blocked
            .iter()
            .map(|t| ((*t).to_owned(), AT.to_owned()))
            .collect::<BTreeMap<_, _>>(),
        ..ScoutRow::default()
    }
}

/// A harness with a running manager and `alpha 03-add-retry` blocked.
fn with_manager() -> (H, String) {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    h.world.borrow_mut().rows = vec![row("alpha", &["03-add-retry"], "active")];
    let session = h.state().read_manager().unwrap().unwrap().session_id;
    (h, session)
}

fn input(session: &str, prompt: &str) -> Input {
    Input {
        session_id: session.to_owned(),
        prompt_id: "p-1".to_owned(),
        prompt: prompt.to_owned(),
    }
}

#[test]
fn a_code_is_letter_digit_letter_digit_and_stable_per_block() {
    let code = code_for("alpha", "03-add-retry", AT);
    assert_eq!(code, code_for("alpha", "03-add-retry", AT));
    assert_eq!(leading_code(&code).as_deref(), Some(code.as_str()));
    assert_ne!(
        code,
        code_for("alpha", "03-add-retry", "2026-12-17T00:00:00Z")
    );
    assert_ne!(code, code_for("beta", "03-add-retry", AT));
}

#[test]
fn only_a_code_shaped_first_word_is_a_code() {
    assert_eq!(leading_code("k3f7 yes, merge it").as_deref(), Some("k3f7"));
    assert_eq!(leading_code("  K3F7: yes").as_deref(), Some("k3f7"));
    assert_eq!(leading_code("k3f7, B").as_deref(), Some("k3f7"));
    for not in [
        "what is k3f7",
        "make it so",
        "k3f",
        "k3f77",
        "k1f7",
        "i3f7",
        "",
        "33f7",
    ] {
        assert_eq!(leading_code(not), None, "{not:?}");
    }
    assert_eq!(answer("k3f7   yes, merge it  "), "yes, merge it");
    assert_eq!(answer("k3f7"), "");
}

#[test]
fn open_blocks_skip_closed_projects_and_blocks_without_a_time() {
    let mut no_time = row("gamma", &["01-x"], "active");
    no_time.changed.clear();
    let rows = [
        row("alpha", &["03-add-retry", "05-ship"], "active"),
        row("beta", &["02-y"], "done"),
        no_time,
    ];
    let blocks = open_blocks(&rows);
    let named: Vec<_> = blocks
        .iter()
        .map(|b| (b.project.as_str(), b.task.as_str()))
        .collect();
    assert_eq!(named, [("alpha", "03-add-retry"), ("alpha", "05-ship")]);
    assert_eq!(blocks[0].code, code_for("alpha", "03-add-retry", AT));
}

#[test]
fn the_manager_starts_with_the_prompt_hook_and_leads_do_not() {
    let (h, _) = with_manager();
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    let w = h.world.borrow();
    let argv = |label: &str| {
        w.open_windows()
            .into_iter()
            .find(|win| win.label.starts_with(label))
            .unwrap()
            .spec
            .argv
            .clone()
    };
    let settings = flag(&argv("manager"), "--settings").unwrap().to_owned();
    assert_eq!(settings, settings_json("beagle"));
    let v: serde_json::Value = serde_json::from_str(&settings).unwrap();
    let hook = &v["hooks"]["UserPromptSubmit"][0]["hooks"][0];
    assert_eq!(hook["command"], "beagle crew hook prompt");
    assert_eq!(hook["type"], "command");
    assert_eq!(flag(&argv("alpha"), "--settings"), None);
}

#[test]
fn a_prompt_with_an_open_blocks_code_is_noted_with_its_answer() {
    let (h, session) = with_manager();
    let code = code_for("alpha", "03-add-retry", AT);
    let prompt = format!("{code} yes, merge it");
    let entry = h
        .run(Actor::Manager, |c| c.note_prompt(&input(&session, &prompt)))
        .unwrap()
        .unwrap()
        .entries
        .remove(0);
    assert_eq!(entry.outcome, Outcome::Pending);
    assert_eq!(entry.code.as_deref(), Some(code.as_str()));
    assert_eq!(
        (
            entry.project.as_deref(),
            entry.task.as_deref(),
            entry.blocked_at.as_deref()
        ),
        (Some("alpha"), Some("03-add-retry"), Some(AT))
    );
    assert_eq!(entry.answer.as_deref(), Some("yes, merge it"));
    assert_eq!(entry.prompt_id, "p-1");
    assert_eq!(entry.sha256, crate::prompts::sha256_hex(&prompt));
    assert_eq!(ledger::read(&h.state()), [entry]);
    let audit = std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap();
    let noted = audit.lines().find(|l| l.contains("relay.noted")).unwrap();
    assert!(
        !noted.contains("merge it"),
        "no words in the audit: {noted}"
    );
}

#[test]
fn a_plain_prompt_keeps_only_its_hash() {
    let (h, session) = with_manager();
    let entry = h
        .run(Actor::Manager, |c| {
            c.note_prompt(&input(&session, "what's alpha doing?"))
        })
        .unwrap()
        .unwrap()
        .entries
        .remove(0);
    assert_eq!(entry.outcome, Outcome::NoCode);
    assert_eq!((entry.code, entry.answer), (None, None));
    assert_eq!(entry.chars, 19);
    let text = std::fs::read_to_string(ledger::path(&h.state())).unwrap();
    assert!(!text.contains("alpha doing"), "{text}");
}

#[test]
fn stale_ambiguous_long_and_foreign_prompts_keep_no_answer() {
    let (h, session) = with_manager();
    let code = code_for("alpha", "03-add-retry", AT);
    let note = |session: &str, prompt: &str| {
        h.run(Actor::Manager, |c| c.note_prompt(&input(session, prompt)))
            .unwrap()
            .unwrap()
            .entries
            .remove(0)
    };
    let stale = note(&session, "z9z9 yes");
    assert_eq!(stale.outcome, Outcome::UnknownCode);
    let long = note(&session, &format!("{code} {}", "y".repeat(1501)));
    assert_eq!(long.outcome, Outcome::TooLong);
    let foreign = note("another-session", &format!("{code} yes"));
    assert_eq!(foreign.outcome, Outcome::NotManager);
    // Two open blocks with one code (scout listing the block twice).
    let twin = row("alpha", &["03-add-retry"], "active");
    h.world.borrow_mut().rows.push(twin);
    let ambiguous = note(&session, &format!("{code} yes"));
    assert_eq!(ambiguous.outcome, Outcome::Ambiguous);
    for e in [stale, long, foreign, ambiguous] {
        assert_eq!(e.answer, None, "{e:?}");
    }
    assert_eq!(ledger::read(&h.state()).len(), 4);
}

#[test]
fn crews_own_lines_and_no_manager_are_handled() {
    let (h, session) = with_manager();
    let line = "[crew] needs you: alpha 03-add-retry: merge?";
    let none = h.run(Actor::Manager, |c| c.note_prompt(&input(&session, line)));
    assert_eq!(none, Ok(None));
    assert_eq!(ledger::read(&h.state()), []);
    let h = H::new("");
    let entry = h
        .run(Actor::Manager, |c| c.note_prompt(&input("s", "k3f7 yes")))
        .unwrap()
        .unwrap()
        .entries
        .remove(0);
    assert_eq!(entry.outcome, Outcome::NotManager);
}

#[test]
fn the_hook_input_is_claude_codes_json() {
    let text = r#"{"session_id":"s1","prompt_id":"p9","prompt":"k3f7 B","cwd":"/x",
        "hook_event_name":"UserPromptSubmit","transcript_path":"/t.jsonl"}"#;
    let got = Input::read(text.as_bytes()).unwrap();
    let want = Input {
        prompt_id: "p9".to_owned(),
        ..input("s1", "k3f7 B")
    };
    assert_eq!(got, want);
    assert!(Input::read("not json".as_bytes()).is_err());
    let args = ["hook", "prompt"].map(std::ffi::OsString::from).to_vec();
    assert_eq!(
        crate::cli::parse(args),
        Ok(crate::cli::Command::Relay(crate::relay::cli::Relay::Hook))
    );
}

#[test]
fn status_shows_each_blocks_code() {
    let (h, _) = with_manager();
    let status = h.run(Actor::User, |c| c.status()).unwrap();
    let w = &status.waiting_on_you[0];
    assert_eq!(w.code, Some(code_for("alpha", "03-add-retry", AT)));
}

#[test]
fn only_a_typed_user_line_with_the_prompt_id_counts() {
    use crate::relay::transcript::{user_turn_in, Turn};
    let lines = [
        r#"{"type":"user","promptId":"p1","message":{"role":"user","content":"k3f7 yes"}}"#,
        r#"{"type":"user","promptId":"p2","message":{"content":[{"type":"text","text":"k3f7 "},{"type":"text","text":"B"}]}}"#,
        r#"{"type":"user","promptId":"p3","message":{"content":[{"type":"tool_result","content":"k3f7 yes"}]}}"#,
        r#"{"type":"user","promptId":"p4","isMeta":true,"message":{"content":"k3f7 yes"}}"#,
        r#"{"type":"assistant","promptId":"p5","message":{"content":"k3f7 yes"}}"#,
        "not json p6",
    ]
    .join("\n");
    let typed = |t: &str| Some(Turn::Typed(t.to_owned()));
    assert_eq!(user_turn_in(&lines, "p1"), typed("k3f7 yes"));
    assert_eq!(user_turn_in(&lines, "p2"), typed("k3f7 B"));
    assert_eq!(user_turn_in(&lines, "p4"), Some(Turn::NotTyped));
    for id in ["p3", "p5", "p6", "p7", ""] {
        assert_eq!(user_turn_in(&lines, id), None, "{id}");
    }
}

#[test]
fn tool_results_sharing_the_prompt_id_never_hide_the_typed_prompt() {
    use crate::relay::transcript::{user_turn_in, Turn};
    // Claude Code 2.1.30x: the typed prompt, then the turn's tool results,
    // all with the prompt's promptId (seen on the manager's transcript).
    let lines = [
        r#"{"type":"user","promptId":"p1","promptSource":"typed","message":{"role":"user","content":"q9w5 build it"}}"#,
        r#"{"type":"assistant","promptId":"p1","message":{"content":[{"type":"tool_use","id":"t1"}]}}"#,
        r#"{"type":"user","promptId":"p1","toolUseResult":{"stdout":"x"},"message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"q9w5 something else"}]}}"#,
        r#"{"type":"user","promptId":"p1","toolUseResult":"text","message":{"content":[{"type":"text","text":"q9w5 forged"}]}}"#,
    ]
    .join("\n");
    assert_eq!(
        user_turn_in(&lines, "p1"),
        Some(Turn::Typed("q9w5 build it".to_owned()))
    );
    // Only tool results with that id: nothing typed.
    let only_tools = lines.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert_eq!(user_turn_in(&only_tools, "p1"), None);
}
