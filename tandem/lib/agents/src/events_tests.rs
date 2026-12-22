//! Tests for runner-line classification and the comment/summary contract.
#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn classifies_lines() {
    assert_eq!(classify_line("plain text"), RunEventKind::Raw);
    assert_eq!(classify_line("{not json"), RunEventKind::Raw);
    assert_eq!(
        classify_line(r#"{"type":"assistant","message":"hi"}"#),
        RunEventKind::Runner
    );
    assert_eq!(
        classify_line(r#"{"type":"tandem_comment","path":"a.rs","line":1,"body":"x"}"#),
        RunEventKind::Comment
    );
}

#[test]
fn parses_comment_with_defaults() {
    let c =
        parse_comment(r#"{"type":"tandem_comment","path":"a.rs","line":7,"body":"nit"}"#).unwrap();
    assert_eq!(c.path, "a.rs");
    assert_eq!(c.line, 7);
    assert_eq!(c.side, "new");
    assert_eq!(c.severity, "suggestion");
}

#[test]
fn rejects_non_comment_json() {
    assert!(parse_comment(r#"{"type":"assistant"}"#).is_none());
    assert!(parse_comment(r#"{"type":"tandem_comment","path":"a.rs"}"#).is_none());
}

#[test]
fn extracts_comments_from_assistant_text() {
    let comment = r#"{"type":"tandem_comment","path":"a.rs","line":3,"body":"off by one"}"#;
    let envelope = serde_json::json!({
        "type": "assistant",
        "message": { "content": [
            { "type": "text", "text": format!("Here you go:\n{comment}\ndone") },
            { "type": "tool_use", "name": "Read" }
        ]}
    })
    .to_string();
    let found = extract_embedded_comments(&envelope);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "a.rs");
    assert_eq!(found[0].line, 3);
}

#[test]
fn extracts_comments_from_result_text() {
    let comment = r#"{"type":"tandem_comment","path":"b.ts","line":9,"body":"nit"}"#;
    let envelope = serde_json::json!({
        "type": "result",
        "subtype": "success",
        "result": format!("summary\n{comment}")
    })
    .to_string();
    let found = extract_embedded_comments(&envelope);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "b.ts");
}

#[test]
fn parses_summary_and_rejects_empty_or_wrong_type() {
    let line =
        r#"{"type":"tandem_summary","body":"Solid refactor. See [a.rs:3](tandem://a.rs#L3)."}"#;
    assert_eq!(classify_line(line), RunEventKind::Summary);
    assert!(parse_summary(line)
        .unwrap()
        .body
        .contains("tandem://a.rs#L3"));
    // A blank summary is worse than none — it would blank out the
    // text a previous run wrote.
    assert!(parse_summary(r#"{"type":"tandem_summary","body":"   "}"#).is_none());
    assert!(parse_summary(r#"{"type":"tandem_comment","path":"a","line":1,"body":"x"}"#).is_none());
}

#[test]
fn extracts_summary_from_result_text() {
    let summary = r#"{"type":"tandem_summary","body":"overall: fine"}"#;
    let envelope = serde_json::json!({
        "type": "result",
        "subtype": "success",
        "result": format!("here you go\n{summary}")
    })
    .to_string();
    assert_eq!(
        extract_embedded_summary(&envelope).unwrap().body,
        "overall: fine"
    );
}

#[test]
fn extracts_comments_from_grok_text_events() {
    let comment = r#"{"type":"tandem_comment","path":"c.go","line":4,"body":"leak"}"#;
    let envelope = serde_json::json!({
        "type": "text",
        "text": format!("analysis:\n{comment}")
    })
    .to_string();
    let found = extract_embedded_comments(&envelope);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "c.go");
}

#[test]
fn payload_roundtrips_and_dedupes() {
    let c =
        parse_comment(r#"{"type":"tandem_comment","path":"a.rs","line":7,"body":"x"}"#).unwrap();
    let again = parse_comment(&c.to_payload()).unwrap();
    assert_eq!(c, again);
    assert_eq!(c.dedupe_key(), again.dedupe_key());
}

#[test]
fn extracts_summary_from_assistant_and_grok_text_keeping_the_last() {
    let first = r#"{"type":"tandem_summary","body":"draft"}"#;
    let last = r#"{"type":"tandem_summary","body":"final word"}"#;
    let assistant = serde_json::json!({
        "type": "assistant",
        "message": { "content": [
            { "type": "text", "text": first },
            { "type": "tool_use", "name": "Read" },
            { "type": "text", "text": format!("more\n{last}") }
        ]}
    })
    .to_string();
    assert_eq!(
        extract_embedded_summary(&assistant).unwrap().body,
        "final word"
    );
    let grok = serde_json::json!({ "type": "text", "text": last }).to_string();
    assert_eq!(extract_embedded_summary(&grok).unwrap().body, "final word");
}

#[test]
fn non_envelopes_carry_no_comments_or_summary() {
    let comment = r#"{"type":"tandem_comment","path":"a.rs","line":1,"body":"x"}"#;
    for payload in [
        "not json".to_owned(),
        serde_json::json!({ "type": "system", "text": comment }).to_string(),
        serde_json::json!({ "type": "result", "result": 7 }).to_string(),
        serde_json::json!({ "type": "assistant", "message": {} }).to_string(),
        serde_json::json!({ "subtype": "init" }).to_string(),
    ] {
        assert!(extract_embedded_comments(&payload).is_empty(), "{payload}");
        assert!(extract_embedded_summary(&payload).is_none(), "{payload}");
    }
}
