//! Whether a pane's input box is empty (`lead/input.rs`): Claude Code's
//! dim ghost text (a suggested prompt) is not typed text.
//!
//! The screens are shaped like `rex capture --format=vt --trim` of real
//! Claude Code panes (2.1.303): each run starts `ESC[0m` and its colours,
//! blanks inside a line are `ESC[nC`, `❯` is followed by a no-break
//! space, and the input line sits between two grey `─` rules. The ghost
//! text is drawn as Claude Code's renderer draws a placeholder: its first
//! character in inverse (the cursor), the rest dim.

use super::lead::H;
use crate::lead::input::{input_is_empty_vt, prompt_is_empty};
use crate::lead::manager::Told;
use crate::lead::Actor;

const RULE: &str = "\x1b[0m\x1b[38;2;136;136;136m────────────────\x1b[0m\r\n";
const STATUS: &str = "\x1b[2C\x1b[0m\x1b[38;2;255;193;7m⏵⏵ auto mode on\x1b[0m\
                      \x1b[38;2;153;153;153m (shift+tab to cycle)\x1b[0m";
/// The suggestion "check the audit", cursor on its first letter.
const GHOST: &str = "\x1b[0m\x1b[7mc\x1b[0m\x1b[2mheck\x1b[1Cthe\x1b[1Caudit\x1b[0m";

/// A pane whose input line is `line`.
fn pane(line: &str) -> String {
    format!("\x1b[0m\x1b[1m⏺\x1b[0m Done.\r\n\r\n{RULE}{line}\r\n{RULE}{STATUS}\n")
}

#[test]
fn an_empty_input_line_is_empty() {
    assert!(input_is_empty_vt(&pane("❯\u{a0}")));
    // A turn running: `❯` grey.
    let busy = "\x1b[0m\x1b[38;2;153;153;153m❯\u{a0}\x1b[0m";
    assert!(input_is_empty_vt(&pane(busy)));
    // Claude Code's own cursor on an empty line: an inverse blank.
    assert!(input_is_empty_vt(&pane("❯\u{a0}\x1b[0m\x1b[7m \x1b[0m")));
}

#[test]
fn a_dim_suggestion_is_empty() {
    assert!(input_is_empty_vt(&pane(&format!("❯\u{a0}{GHOST}"))));
    // Without the cursor (the pane not focused): all dim.
    let all_dim = "❯\u{a0}\x1b[0m\x1b[2mcheck\x1b[1Cthe\x1b[1Caudit\x1b[0m";
    assert!(input_is_empty_vt(&pane(all_dim)));
    // The text screen reads it as typed: why crew reads VT.
    assert!(!prompt_is_empty("❯\u{a0}check the audit"));
}

#[test]
fn typed_text_is_not_empty() {
    assert!(!input_is_empty_vt(&pane("❯\u{a0}do\x1b[1Cwe\x1b[1Chave")));
    assert!(!input_is_empty_vt(&pane("❯\u{a0}w")));
    // Typed, then a dim completion after it (a command's argument hint).
    let hint = "❯\u{a0}/commit\x1b[0m\x1b[2m\x1b[1C[message]\x1b[0m";
    assert!(!input_is_empty_vt(&pane(hint)));
    // One typed letter under the cursor: inverse, but no dim text after.
    assert!(!input_is_empty_vt(&pane("❯\u{a0}\x1b[7mw\x1b[0m")));
    // Text after a reset that followed dim text is typed again.
    let reset = "❯\u{a0}\x1b[2mghost\x1b[0m\x1b[1Ctyped";
    assert!(!input_is_empty_vt(&pane(reset)));
    let normal = "❯\u{a0}\x1b[2mghost\x1b[22mtyped";
    assert!(!input_is_empty_vt(&pane(normal)));
}

#[test]
fn a_colour_value_is_not_read_as_dim() {
    // `38;5;2` and `38;2;2;2;2` carry a 2 that is a colour, not SGR 2.
    assert!(!input_is_empty_vt(&pane("❯\u{a0}\x1b[38;5;2mtyped\x1b[0m")));
    assert!(!input_is_empty_vt(&pane(
        "❯\u{a0}\x1b[38;2;2;2;2mtyped\x1b[0m"
    )));
    assert!(!input_is_empty_vt(&pane(
        "❯\u{a0}\x1b[38:2::2:2:2mtyped\x1b[0m"
    )));
}

#[test]
fn no_input_line_is_not_empty() {
    assert!(!input_is_empty_vt(""));
    let dialog = "Do you want to proceed?\r\n\x1b[0m\x1b[38;5;4m❯\x1b[1C1.\x1b[1CYes\x1b[0m\r\n";
    assert!(!input_is_empty_vt(dialog), "a menu's cursor line");
    assert!(!input_is_empty_vt(
        "Do you trust the files in this folder?\r\n"
    ));
    // `❯` inside a line of output is not the input line.
    assert!(!input_is_empty_vt("$ echo ❯\r\n"));
}

#[test]
fn escape_strings_and_borders_draw_nothing() {
    let osc = "❯\u{a0}\x1b]8;;https://example.com\x07\x1b]8;;\x1b\\│";
    assert!(input_is_empty_vt(&pane(osc)));
}

/// A running manager whose pane shows `text` as text and `vt` with its
/// styling.
fn manager_showing(text: &str, vt: &str) -> H {
    let h = H::new("");
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let block = h.state().read_manager().unwrap().unwrap().rex.block_id;
    let mut w = h.world.borrow_mut();
    w.screens.insert(block.clone(), text.to_owned());
    w.vt_screens.insert(block, vt.to_owned());
    drop(w);
    h
}

fn tell(h: &H) -> Told {
    let mut out = Vec::new();
    h.run(Actor::Watcher, |c| {
        c.tell_manager("test", "[crew] hello", &mut out)
    })
}

#[test]
fn crew_types_over_a_suggestion_but_not_over_a_draft() {
    let text = "❯ check the audit";
    let h = manager_showing(text, &pane(&format!("❯\u{a0}{GHOST}")));
    assert_eq!(tell(&h), Told::Sent);
    let typed = h
        .world
        .borrow()
        .typed
        .iter()
        .any(|(_, t)| t == "[crew] hello");
    assert!(typed);

    let h = manager_showing(text, &pane("❯\u{a0}check\x1b[1Cthe\x1b[1Caudit"));
    assert_eq!(tell(&h), Told::Busy, "the user's own draft");
}

#[test]
fn without_a_vt_capture_crew_reads_the_text_screen() {
    let h = manager_showing("❯ check the audit", "");
    h.world.borrow_mut().vt_fails = true;
    assert_eq!(tell(&h), Told::Busy, "text can't tell a suggestion apart");

    let h = manager_showing("❯ ", "");
    h.world.borrow_mut().vt_fails = true;
    assert_eq!(tell(&h), Told::Sent);
}
