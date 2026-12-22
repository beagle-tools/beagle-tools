//! State-transition tests for the TUI (no terminal).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;
use crate::model::SectionHeader;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::fs;

pub(super) fn key(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn day(s: &str) -> Day {
    Day::parse(s).unwrap()
}

fn name(s: &str) -> Name {
    Name::collection(s).unwrap()
}

pub(super) fn section(store: &Store, coll: &str, date: &str, id: &str, link: Option<&str>) {
    let header = SectionHeader {
        title: format!("{id} title"),
        tag: Some("proposal".to_owned()),
        link: link.map(str::to_owned),
    };
    store
        .upsert_section(
            &name(coll),
            day(date),
            &Name::section(id).unwrap(),
            &header,
            None,
            "",
        )
        .unwrap();
}

/// `acme` with two days (the newest with globex + initech and a long
/// overview), and `zeta` with one.
pub(super) fn fixture() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    let long = (0..200)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    for (c, d) in [
        ("acme", "2026-12-21"),
        ("acme", "2026-12-22"),
        ("zeta", "2026-12-01"),
    ] {
        store
            .upsert_doc(&name(c), day(d), Some(&format!("{c} {d}")), Some(&long), "")
            .unwrap();
    }
    section(
        &store,
        "acme",
        "2026-12-22",
        "globex",
        Some("https://example.com/globex"),
    );
    section(&store, "acme", "2026-12-22", "initech", None);
    section(&store, "acme", "2026-12-21", "initech", None);
    (tmp, store)
}

/// Opens acme's newest digest (level Doc, overview selected).
pub(super) fn open_doc(app: &mut App) {
    key(app, KeyCode::Enter);
    key(app, KeyCode::Enter);
    assert_eq!(app.level, Level::Doc);
}

#[test]
fn opens_on_collections_previewing_the_newest_digest() {
    let (_tmp, store) = fixture();
    let app = App::new(store);
    assert_eq!(app.level, Level::Collections);
    assert_eq!(app.item_count(), 2);
    assert_eq!(app.current_day(), Some(day("2026-12-22")));
    assert!(app.doc.is_some());
}

#[test]
fn enter_walks_collections_days_doc_content_and_esc_walks_back() {
    let (_tmp, store) = fixture();
    let mut app = App::new(store);
    key(&mut app, KeyCode::Enter);
    assert_eq!((app.level, app.item_count()), (Level::Days, 2));
    key(&mut app, KeyCode::Enter);
    assert_eq!((app.level, app.item_count()), (Level::Doc, 3));
    key(&mut app, KeyCode::Char('j'));
    assert_eq!(app.selected_section().unwrap().id, "globex");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.focus, Focus::Content);
    for (level, focus) in [
        (Level::Doc, Focus::List),
        (Level::Days, Focus::List),
        (Level::Collections, Focus::List),
        (Level::Collections, Focus::List),
    ] {
        key(&mut app, KeyCode::Esc);
        assert_eq!((app.level, app.focus), (level, focus));
    }
}

#[test]
fn moving_in_collections_previews_each_collections_newest_digest() {
    let (_tmp, store) = fixture();
    let mut app = App::new(store);
    key(&mut app, KeyCode::Char('j'));
    assert_eq!(app.collection(), Some(name("zeta")));
    assert_eq!(app.current_day(), Some(day("2026-12-01")));
    key(&mut app, KeyCode::Char('j')); // clamps
    assert_eq!(app.coll, 1);
}

#[test]
fn brackets_move_between_days_keeping_the_section() {
    let (_tmp, store) = fixture();
    let mut app = App::new(store);
    key(&mut app, KeyCode::Char('['));
    assert!(app.status.as_deref().unwrap().contains("open a collection"));
    open_doc(&mut app);
    key(&mut app, KeyCode::Char('j'));
    key(&mut app, KeyCode::Char('j'));
    assert_eq!(app.selected_section().unwrap().id, "initech");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(app.current_day(), Some(day("2026-12-21")));
    assert_eq!(app.selected_section().unwrap().id, "initech");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(app.status.as_deref(), Some("no older digest"));
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(app.status.as_deref(), Some("already on the newest digest"));
}

#[test]
fn live_reload_keeps_the_place_and_follows_a_new_day() {
    let (tmp, store) = fixture();
    let mut app = App::new(store.clone());
    open_doc(&mut app);
    key(&mut app, KeyCode::Char('j'));
    section(&store, "acme", "2026-12-22", "a-first", None);
    app.reload();
    assert_eq!(app.selected_section().unwrap().id, "globex", "same section");
    store
        .upsert_doc(&name("acme"), day("2026-12-23"), Some("next"), None, "")
        .unwrap();
    app.reload();
    assert_eq!(app.current_day(), Some(day("2026-12-23")));
    assert_eq!(app.status.as_deref(), Some("new digest: 2026-12-23"));
    fs::remove_dir_all(tmp.path().join("acme")).unwrap();
    app.reload();
    assert_eq!(app.collection(), Some(name("zeta")));
}

#[test]
fn links_and_ids_need_a_section() {
    let (_tmp, store) = fixture();
    let mut app = App::new(store);
    open_doc(&mut app);
    key(&mut app, KeyCode::Char('o'));
    assert!(app.status.as_deref().unwrap().contains("pick a section"));
    key(&mut app, KeyCode::Char('j'));
    key(&mut app, KeyCode::Char('j')); // initech has no link
    key(&mut app, KeyCode::Char('o'));
    assert_eq!(app.status.as_deref(), Some("initech title has no link"));
    key(&mut app, KeyCode::Char('Y'));
    assert_eq!(app.status.as_deref(), Some("initech title has no link"));
}

#[test]
fn an_empty_store_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::new(Store::new(tmp.path()));
    assert!(app.doc.is_none());
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.status.as_deref(), Some("no collections yet"));
    key(&mut app, KeyCode::Char('i'));
    assert_eq!(app.status.as_deref(), Some("no collection on screen"));
}

fn render(app: &mut App) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 30)).unwrap();
    terminal.draw(|f| view::draw(f, app)).unwrap();
    let buf = terminal.backend().buffer().clone();
    buf.content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect()
}

#[test]
fn the_day_list_and_the_digest_lead_with_titles_and_untitled_is_loud() {
    let (_tmp, store) = fixture();
    section(&store, "acme", "2026-12-20", "globex", None); // a digest with no title
    let mut app = App::new(store);
    key(&mut app, KeyCode::Enter);
    let screen = render(&mut app);
    assert!(screen.contains("acme 2026-12-22"), "the newest title");
    assert!(screen.contains(doc::UNTITLED), "{screen}");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('j'));
    let screen = render(&mut app);
    assert!(screen.contains("[proposal]") && screen.contains("globex title"));
    app.help = true;
    assert!(render(&mut app).contains("older / newer day"));
}
