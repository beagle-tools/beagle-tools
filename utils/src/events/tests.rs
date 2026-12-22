// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use super::*;

/// A scout record exactly as v1 writers produced it, before `rex` existed.
const SCOUT_V1: &str = r#"{"v":1,"id":"5f0c9a2e-0000-4000-8000-000000000000","time":"2026-11-25T18:51:21Z","tool":"scout","kind":"blocked","project":"rate-limit-the-api","project_title":"Rate-limit the public API","task":"03-open-pr","task_title":"Open the PR","title":"Scout · rate-limit-the-api","subtitle":"■ Needs you: 03-open-pr · Open the PR","body":"Push branch fix-retry and open a PR?","link":"beagle://scout/projects/rate-limit-the-api/tasks/03-open-pr"}"#;

fn rex_record() -> Record {
    Record {
        v: VERSION,
        id: "0b6c1a52-0000-4000-8000-000000000000".into(),
        time: "2026-12-08T10:00:00Z".into(),
        tool: "rex".into(),
        kind: "blocked".into(),
        project: "session:01a251ad".into(),
        project_title: "api".into(),
        task: None,
        task_title: Some("tests".into()),
        title: "Rex · api".into(),
        subtitle: "■ Needs you: tests".into(),
        body: "Allow edit to src/lib.rs?".into(),
        link: "beagle://rex/sessions/session%3A01a251ad".into(),
        rex: Some(Rex {
            block: Some("block:01a2".into()),
            host: Some("laptop".into()),
        }),
    }
}

#[test]
fn an_old_scout_record_still_parses_and_writes_back_the_same() {
    let r: Record = serde_json::from_str(SCOUT_V1).unwrap();
    assert_eq!(r.tool, "scout");
    assert_eq!(r.rex, None);
    assert_eq!(serde_json::to_string(&r).unwrap(), SCOUT_V1);
}

#[test]
fn a_rex_record_round_trips() {
    let r = rex_record();
    let line = serde_json::to_string(&r).unwrap();
    assert!(line.contains(r#""rex":{"block":"block:01a2","host":"laptop"}"#));
    assert_eq!(serde_json::from_str::<Record>(&line).unwrap(), r);

    let bare = Record {
        rex: Some(Rex::default()),
        ..rex_record()
    };
    let line = serde_json::to_string(&bare).unwrap();
    assert!(line.ends_with(r#""rex":{}}"#));
    assert_eq!(serde_json::from_str::<Record>(&line).unwrap(), bare);
}

#[test]
fn append_writes_lines_and_rotates_a_full_spool() {
    let dir = tempfile::tempdir().unwrap();
    append(dir.path(), &rex_record()).unwrap();
    append(dir.path(), &rex_record()).unwrap();
    let path = spool(dir.path(), "rex");
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 2);

    let full = "x".repeat(usize::try_from(MAX_SPOOL_BYTES).unwrap());
    std::fs::write(&path, full).unwrap();
    append(dir.path(), &rex_record()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
    assert!(rotated(&path).is_file());
    assert!(dir.path().join("rex.jsonl.1").is_file());
}

#[test]
fn terminal_tail_strips_escapes_and_control_characters() {
    let raw = "\x1b[1;32m✓ passed\x1b[0m\r\n\x1b]0;title\x07tab\there  \n\x1b]8;;https://x\x1b\\link\x1b]8;;\x1b\\\n\x1b(Bdone\x08\x00";
    assert_eq!(terminal_tail(raw), "✓ passed\ntab here\nlink\ndone");
}

#[test]
fn terminal_tail_trims_blank_runs() {
    assert_eq!(terminal_tail("\n\n a\n\n\n\nb\n\n"), " a\n\nb");
    assert_eq!(terminal_tail(""), "");
}

#[test]
fn terminal_tail_keeps_the_end_from_a_whole_line() {
    let raw = (0..500)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let body = terminal_tail(&raw);
    assert!(body.chars().count() <= MAX_BODY_CHARS);
    assert!(body.starts_with("…\nline "));
    assert!(body.ends_with("line 499"));

    let one_long_line = "y".repeat(5000);
    let body = terminal_tail(&one_long_line);
    assert_eq!(body.chars().count(), MAX_BODY_CHARS);
    assert!(body.starts_with("…\ny"));
}

#[test]
fn short_escapes_and_8_bit_csi_are_stripped() {
    assert_eq!(strip_terminal("a\u{1b}7b\u{9b}31mc\u{1b}"), "abc");
}
