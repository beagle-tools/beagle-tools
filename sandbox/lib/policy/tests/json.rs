//! The hook's small JSON reader and writer on their own.

use beagle_sandbox_policy::json::{parse, quote, Value};

#[test]
fn parses_hook_input() {
    let v = parse(
        r#"{"tool_name":"Bash","tool_input":{"command":"echo \"hi\"\né😀","n":-1.5e3,"ok":[true,null]}}"#,
    );
    let v = v.unwrap_or(Value::Null);
    let cmd = v
        .get("tool_input")
        .and_then(|t| t.get("command"))
        .and_then(Value::as_str);
    assert_eq!(cmd, Some("echo \"hi\"\n\u{e9}\u{1f600}"));
    assert_eq!(v.get("tool_name").and_then(Value::as_str), Some("Bash"));
}

#[test]
fn rejects_bad_json() {
    for bad in ["", "{", r#"{"a":}"#, r#"{"a":1} x"#, r#""\x""#, "[1,]"] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn quote_round_trips() {
    let s = "a\"b\\c\nd\u{1}é\r\t";
    assert_eq!(parse(&quote(s)), Ok(Value::String(s.to_owned())));
}

#[test]
fn only_objects_have_members() {
    assert_eq!(Value::Null.get("a"), None);
    assert_eq!(Value::Bool(true).as_str(), None);
    assert_eq!(parse("false"), Ok(Value::Bool(false)));
}

#[test]
fn quote_escapes_control_characters() {
    assert_eq!(quote("a\r\tb\u{1}"), r#""a\r\tb\u0001""#);
}

#[test]
fn every_escape_and_surrogate_pairs() {
    assert_eq!(
        parse(r#""\/\b\f\r\t\u00e9\ud83d\ude00""#),
        Ok(Value::String("/\u{8}\u{c}\r\t\u{e9}\u{1f600}".to_owned()))
    );
}

#[test]
fn malformed_input_says_what_is_wrong() {
    let deep = format!("{}{}", "[".repeat(70), "]".repeat(70));
    for (bad, why) in [
        (deep.as_str(), "nested too deeply"),
        (r#"{"a":1 "b":2}"#, "expected `,` or `}` at byte 7"),
        ("[1 2]", "expected `,` or `]` at byte 3"),
        (r#""abc"#, "unterminated string"),
        (r#""abc\"#, "unterminated escape"),
        (r#""\ud83d\u0041""#, "bad surrogate pair"),
        (r#""\ud83dx""#, "expected `\\u` at byte 7"),
        (r#""\udc00""#, "bad \\u escape"),
        (r#""\u00zz""#, "invalid digit found in string"),
        ("\"\\u00€\"", "incomplete utf-8 byte sequence from index 2"),
    ] {
        assert_eq!(parse(bad), Err(why.to_owned()), "{bad}");
    }
}
