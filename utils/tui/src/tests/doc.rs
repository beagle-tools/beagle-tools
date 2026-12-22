//! Tests for `doc`: the document building blocks.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use super::*;

fn text(line: &DocLine) -> String {
    line.line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn blank_is_an_empty_prose_line() {
    let line = blank();
    assert!(!line.pre);
    assert_eq!(text(&line), "");
}

#[test]
fn a_rule_is_dim_preformatted_and_labelled() {
    let line = rule("files");
    assert!(line.pre);
    assert_eq!(text(&line), format!("── files {}", "─".repeat(40)));
    assert_eq!(line.line.style.fg, Some(Color::DarkGray));
    assert_eq!(dim().fg, Some(Color::DarkGray));
}

#[test]
fn a_link_row_pads_the_label_and_underlines_the_url() {
    let line = link("pr", 6, "o", "https://example.com/pr/1");
    assert!(line.pre);
    assert_eq!(text(&line), "pr    https://example.com/pr/1  [o]");
    let url = &line.line.spans[1];
    assert_eq!(url.style.fg, Some(Color::Blue));
    assert!(url.style.add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn a_diagram_gets_a_blank_line_a_rule_and_its_styled_body() {
    let mut out = Vec::new();
    push_diagram(&mut out, "flow", "a \u{1b}[31mb\u{1b}[0m\nc");
    let texts: Vec<String> = out.iter().map(text).collect();
    assert_eq!(texts[0], "");
    assert!(texts[1].starts_with("── diagram · flow "), "{}", texts[1]);
    assert_eq!(&texts[2..], ["a b", "c"]);
    assert!(out[2].pre && out[3].pre);
    assert_eq!(out[2].line.spans[1].style.fg, Some(Color::Red));
}

#[test]
fn warnings_are_red_and_skipped_when_there_are_none() {
    let mut out = Vec::new();
    push_warnings(&mut out, Some("warnings"), &[]);
    assert_eq!(out.len(), 0);

    push_warnings(&mut out, Some("warnings"), &["bad date".to_owned()]);
    let texts: Vec<String> = out.iter().map(text).collect();
    assert_eq!(texts[0], "");
    assert!(texts[1].starts_with("── warnings "), "{}", texts[1]);
    assert_eq!(texts[2], "! bad date");
    assert_eq!(out[2].line.style.fg, Some(Color::Red));

    let mut bare = Vec::new();
    push_warnings(&mut bare, None, &["one".to_owned(), "two".to_owned()]);
    let texts: Vec<String> = bare.iter().map(text).collect();
    assert_eq!(texts, ["", "! one", "! two"]);
}
