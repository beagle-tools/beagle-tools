//! Tests for `ansi`.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use super::*;

fn line_text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn plain_text_passes_through_unchanged() {
    let text = to_text("┌──┐\n│ x│\n└──┘");
    let rendered: Vec<String> = text.lines.iter().map(line_text).collect();
    assert_eq!(rendered, ["┌──┐", "│ x│", "└──┘"]);
}

#[test]
fn sgr_styles_apply_and_reset() {
    let text = to_text("a \u{1b}[1;31mBUG\u{1b}[0m b");
    let spans = &text.lines[0].spans;
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[1].content.as_ref(), "BUG");
    assert_eq!(spans[1].style.fg, Some(Color::Red));
    assert!(spans[1].style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(spans[2].style, Style::default());
}

#[test]
fn escape_codes_are_zero_width() {
    let source = "│ \u{1b}[32mhealthy\u{1b}[0m │";
    assert_eq!(line_text(&to_text(source).lines[0]), "│ healthy │");
}

#[test]
fn style_persists_across_lines_until_reset() {
    let text = to_text("\u{1b}[33mline one\nline two\u{1b}[0m\nline three");
    assert_eq!(text.lines[1].spans[0].style.fg, Some(Color::Yellow));
    assert_eq!(text.lines[2].spans[0].style.fg, None);
}

#[test]
fn indexed_and_truecolor_parse() {
    let text = to_text("\u{1b}[38;5;196mX\u{1b}[0m\u{1b}[38;2;10;20;30mY");
    let spans = &text.lines[0].spans;
    assert_eq!(spans[0].style.fg, Some(Color::Indexed(196)));
    assert_eq!(spans[1].style.fg, Some(Color::Rgb(10, 20, 30)));
}

#[test]
fn non_sgr_sequences_are_stripped() {
    // Cursor-up and erase-line sequences must vanish without styling.
    assert_eq!(line_text(&to_text("\u{1b}[2Ka\u{1b}[1Ab").lines[0]), "ab");
}

#[test]
fn strip_removes_codes_and_preserves_text_and_newlines() {
    let source = "│ \u{1b}[1;31mBUG\u{1b}[0m │\nplain\n\u{1b}[2Kx";
    assert_eq!(strip(source), "│ BUG │\nplain\nx");
    assert_eq!(strip("no codes"), "no codes");
}

#[test]
fn malformed_input_never_panics() {
    for source in [
        "\u{1b}",
        "\u{1b}[",
        "\u{1b}[31",
        "\u{1b}[;;;m x",
        "\u{1b}[38;5m x",
    ] {
        let _ = to_text(source); // must not panic
    }
    // Unterminated CSI swallows the rest of its line only.
    let text = to_text("\u{1b}[31 lost\nkept");
    assert_eq!(line_text(&text.lines[1]), "kept");
}

#[test]
fn every_modifier_turns_on_and_off() {
    let on = [
        (1, Modifier::BOLD),
        (2, Modifier::DIM),
        (3, Modifier::ITALIC),
        (4, Modifier::UNDERLINED),
        (7, Modifier::REVERSED),
        (9, Modifier::CROSSED_OUT),
    ];
    for (code, modifier) in on {
        let text = to_text(&format!("\u{1b}[{code}mx"));
        assert!(
            text.lines[0].spans[0].style.add_modifier.contains(modifier),
            "{code}"
        );
    }
    let off = [
        (22, Modifier::BOLD | Modifier::DIM),
        (23, Modifier::ITALIC),
        (24, Modifier::UNDERLINED),
        (27, Modifier::REVERSED),
        (29, Modifier::CROSSED_OUT),
    ];
    for (code, modifier) in off {
        let text = to_text(&format!("\u{1b}[1;2;3;4;7;9m\u{1b}[{code}mx"));
        let style = text.lines[0].spans[0].style;
        assert!(!style.add_modifier.intersects(modifier), "{code}");
    }
}

#[test]
fn every_basic_and_bright_color_maps() {
    let basic = [
        Color::Black,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::Gray,
    ];
    let bright = [
        Color::DarkGray,
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
        Color::White,
    ];
    for (i, (b, l)) in basic.iter().zip(bright).enumerate() {
        let style = |code: usize| to_text(&format!("\u{1b}[{code}mx")).lines[0].spans[0].style;
        assert_eq!(style(30 + i).fg, Some(*b), "fg {i}");
        assert_eq!(style(40 + i).bg, Some(*b), "bg {i}");
        assert_eq!(style(90 + i).fg, Some(l), "bright fg {i}");
        assert_eq!(style(100 + i).bg, Some(l), "bright bg {i}");
    }
}

#[test]
fn defaults_reset_one_side_and_bare_m_resets_all() {
    let text = to_text("\u{1b}[31;42mA\u{1b}[39mB\u{1b}[49mC\u{1b}[1;31mD\u{1b}[mE");
    let spans = &text.lines[0].spans;
    assert_eq!(
        (spans[0].style.fg, spans[0].style.bg),
        (Some(Color::Red), Some(Color::Green))
    );
    assert_eq!(
        (spans[1].style.fg, spans[1].style.bg),
        (None, Some(Color::Green))
    );
    assert_eq!((spans[2].style.fg, spans[2].style.bg), (None, None));
    assert_eq!(spans[4].style, Style::default());
}

#[test]
fn extended_backgrounds_and_bad_colors() {
    let text =
        to_text("\u{1b}[48;5;21mA\u{1b}[0;48;2;1;2;3mB\u{1b}[0;38;2;300;0;0mC\u{1b}[0;38;5;999mD");
    let spans = &text.lines[0].spans;
    assert_eq!(spans[0].style.bg, Some(Color::Indexed(21)));
    assert_eq!(spans[1].style.bg, Some(Color::Rgb(1, 2, 3)));
    // Out-of-range components are dropped, not wrapped.
    assert_eq!(spans[2].style.fg, None);
    assert_eq!(spans[3].style.fg, None);
}

#[test]
fn unknown_codes_are_ignored() {
    let text = to_text("\u{1b}[5;31;58mx");
    assert_eq!(text.lines[0].spans[0].style.fg, Some(Color::Red));
}

#[test]
fn strip_drops_bare_escapes() {
    assert_eq!(strip("a\u{1b}b\u{1b}[31"), "ab");
}
