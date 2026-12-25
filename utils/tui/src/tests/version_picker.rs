//! Tests for `version_picker`: the listing, the rows, the keys and the
//! picker loop on a test backend with canned events.
#![allow(clippy::expect_used, clippy::unwrap_used)] // panicking is the correct failure mode in tests

use std::collections::VecDeque;

use ratatui::backend::TestBackend;

use super::*;

const CHANNEL: Channel = Channel {
    repo: "acme/widgets",
    tag_prefix: "widgets-v",
    asset_prefix: "widgets",
    binary: "widgets",
    companions: &[],
};

fn versions() -> Vec<Version> {
    ["0.3.0", "0.2.0", "0.1.0"]
        .iter()
        .map(|s| s.parse().expect("version"))
        .collect()
}

fn version(s: &str) -> Version {
    s.parse().expect("version")
}

fn press(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// Runs the picker on a test backend over `events`; an exhausted queue is
/// an input error, so a test that forgets to finish fails instead of hanging.
fn pick(events: Vec<Event>) -> (std::io::Result<Option<Version>>, String) {
    let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
    let mut queue: VecDeque<Event> = events.into();
    let picked = run(
        &mut terminal,
        "widgets",
        &CHANNEL,
        &versions(),
        version("0.2.0"),
        || {
            queue
                .pop_front()
                .ok_or(std::io::Error::other("no more input"))
        },
    );
    let screen = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    (picked, screen)
}

#[test]
fn plain_listing_marks_latest_and_current() {
    assert_eq!(
        plain_listing(&CHANNEL, &versions(), version("0.2.0")),
        "widgets-v0.3.0  latest\nwidgets-v0.2.0  current\nwidgets-v0.1.0\n"
    );
}

#[test]
fn rows_carry_both_markers_for_a_current_latest() {
    let line = release_line("widgets-v1.0.0", true, true);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(
        text.contains("latest") && text.contains("current"),
        "{text}"
    );
}

#[test]
fn an_empty_release_list_picks_nothing_without_touching_the_terminal() {
    assert_eq!(
        pick_version("widgets", &CHANNEL, &[], version("0.1.0")).unwrap(),
        None
    );
}

#[test]
fn keys_move_clamp_jump_and_finish() {
    let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
    assert_eq!(step(plain(KeyCode::Char('j')), 0, 2), Step::Move(1));
    assert_eq!(step(plain(KeyCode::Down), 2, 2), Step::Move(2));
    assert_eq!(step(plain(KeyCode::Char('k')), 0, 2), Step::Move(0));
    assert_eq!(step(plain(KeyCode::Up), 2, 2), Step::Move(1));
    assert_eq!(step(plain(KeyCode::Char('G')), 0, 2), Step::Move(2));
    assert_eq!(step(plain(KeyCode::End), 0, 2), Step::Move(2));
    assert_eq!(step(plain(KeyCode::Char('g')), 2, 2), Step::Move(0));
    assert_eq!(step(plain(KeyCode::Home), 2, 2), Step::Move(0));
    assert_eq!(step(plain(KeyCode::Char('x')), 1, 2), Step::Move(1));
    assert_eq!(step(plain(KeyCode::Enter), 1, 2), Step::Pick);
    assert_eq!(step(plain(KeyCode::Char('q')), 1, 2), Step::Cancel);
    assert_eq!(step(plain(KeyCode::Esc), 1, 2), Step::Cancel);
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(step(ctrl_c, 1, 2), Step::Cancel);
    // A plain `c` is not ctrl-c.
    assert_eq!(step(plain(KeyCode::Char('c')), 1, 2), Step::Move(1));
}

#[test]
fn enter_installs_the_row_the_keys_moved_to() {
    let release = Event::Key(KeyEvent::new_with_kind(
        KeyCode::Char('j'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));
    let (picked, screen) = pick(vec![
        Event::Resize(60, 8), // not a key: ignored
        press(KeyCode::Char('j')),
        release, // key releases are ignored
        press(KeyCode::Enter),
    ]);
    assert_eq!(picked.unwrap(), Some(version("0.2.0")));
    assert!(screen.contains("widgets versions"), "{screen}");
    assert!(screen.contains("widgets-v0.3.0"), "{screen}");
    assert!(screen.contains("latest"), "{screen}");
    assert!(screen.contains("current"), "{screen}");
}

#[test]
fn quitting_picks_nothing() {
    for quit in [press(KeyCode::Char('q')), press(KeyCode::Esc)] {
        assert_eq!(pick(vec![quit]).0.unwrap(), None);
    }
}

#[test]
fn an_input_error_ends_the_picker_with_that_error() {
    let err = pick(Vec::new()).0.unwrap_err();
    assert_eq!(err.to_string(), "no more input");
}
