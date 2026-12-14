//! The TUI's main screen drawn on the status fixture (`TestBackend`, as
//! text): header, the three lists, the selected row's pane, the STOP bar,
//! the watcher, and the cursor across refreshes.

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::lead::H;
use super::status::{fixture, T0};
use super::tui_data::view;
use crate::tui::app::{App, Effect, Item};
use crate::tui::keys::Action;
use crate::tui::view::draw;

/// The screen as text, one trimmed line per row.
fn screen(app: &App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_owned()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn app(h: &H) -> App {
    let mut app = App {
        half_page: 2,
        ..App::default()
    };
    app.update(Ok(view(h)));
    app
}

/// The screen's line holding `needle`.
fn line<'a>(screen: &'a str, needle: &str) -> &'a str {
    screen
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?} in\n{screen}"))
}

#[test]
fn the_main_screen_shows_the_whole_crew() {
    let h = fixture();
    let app = app(&h);
    let s = screen(&app, 130, 32);
    let header = s.lines().next().unwrap();
    assert!(
        header.starts_with(" beagle crew   manager ○ none   watcher ✗ not running   STOP off"),
        "{s}"
    );
    assert!(header.ends_with("5 projects · 1 alive · 2 waiting"), "{s}");

    // Waiting on you: alpha's question (asked 1h ago) before beta's (no
    // reason logged), the cursor on the first.
    let alpha = line(&s, "Which container runtime");
    assert!(
        alpha.contains("▶ alpha") && alpha.contains("04 Pick a container runtime"),
        "{s}"
    );
    assert!(alpha.contains(" 1h ") && alpha.contains('●'), "{s}");
    assert!(
        line(&s, "02-ask").contains("beta") && line(&s, "02-ask").contains('◌'),
        "{s}"
    );
    assert!(s.find("Which container runtime") < s.find("02-ask"), "{s}");

    // Leads, in scout's order.
    let leads = &s[s.find("╭ Leads").unwrap()..];
    let lead = |p: &str| line(leads, &format!("  {p} "));
    let a = lead("alpha");
    for want in [
        "● alive",
        "03 Add retry to the fetcher",
        "working",
        "2/5",
        "10m",
    ] {
        assert!(a.contains(want), "alpha lead row lacks {want:?}:\n{s}");
    }
    assert!(lead("beta").contains("◌ dead"), "{s}");
    assert!(
        lead("gamma").contains("○ none") && lead("gamma").contains('—'),
        "{s}"
    );
    assert!(
        lead("epsilon").contains("○ stopped") && lead("epsilon").contains("waiting"),
        "{s}"
    );
    assert!(lead("zeta").contains("○ retired"), "{s}");
    let manager = &s[s.find("╭ Manager").unwrap()..];
    assert!(line(manager, "  manager ").contains("○ none"), "{s}");

    // The selected row's pane: its question, the newest log lines first,
    // the lead.
    assert!(s.contains("╭ alpha · 04 Pick a container runtime"), "{s}");
    assert!(
        s.contains("blocked 1h ago: Which container runtime: podman or docker?"),
        "{s}"
    );
    assert!(
        s.find("14:50  tests pass") < s.find("14:00  working → blocked"),
        "{s}"
    );
    let lead_line = line(&s, "lead ● alive · opus · session ");
    assert!(lead_line.contains("window crew-test · alpha"), "{s}");
    assert!(s.lines().last().unwrap().contains("enter:open"), "{s}");
}

#[test]
fn the_pane_follows_the_cursor() {
    let h = fixture();
    let mut app = app(&h);
    app.apply(Action::Bottom);
    assert_eq!(app.selected(), Some(Item::Manager));
    assert!(screen(&app, 130, 32).contains("╭ manager"));
    app.apply(Action::Up);
    app.apply(Action::Up);
    assert_eq!(app.selected(), Some(Item::Lead(3)));
    let s = screen(&app, 130, 32);
    assert!(s.contains("╭ epsilon · 05-ci"), "{s}");
    assert!(line(&s, "lead ○ stopped").contains("session"), "{s}");
}

#[test]
fn stop_turns_the_header_into_a_red_bar() {
    let h = fixture();
    h.state().set_stop(T0 - 60, "user").unwrap();
    let s = screen(&app(&h), 130, 32);
    let header = s.lines().next().unwrap();
    assert!(
        header.starts_with(" STOP set 2026-12-11T14:59:00Z by user"),
        "{s}"
    );
    assert!(header.contains("`beagle crew unstop` clears it"), "{s}");
}

#[test]
fn the_watcher_is_green_when_fresh_and_red_when_late() {
    let h = fixture();
    let live = h.record("alpha").pid.unwrap();
    h.state().write_heartbeat(live, T0 - 8, T0 - 3600).unwrap();
    assert!(screen(&app(&h), 130, 32).contains("watcher ● 8s ago   STOP off"));
    h.state()
        .write_heartbeat(live, T0 - 500, T0 - 3600)
        .unwrap();
    assert!(screen(&app(&h), 130, 32).contains("watcher ● 8m ago, late"));
}

#[test]
fn the_cursor_stays_on_its_row_when_rows_come_and_go() {
    let h = fixture();
    let mut app = app(&h);
    for _ in 0..5 {
        app.apply(Action::Down);
    }
    assert_eq!(app.project_of(app.selected().unwrap()), Some("epsilon"));
    // alpha's question is answered: one row fewer above the cursor.
    h.world.borrow_mut().rows[0].blocked.clear();
    app.update(Ok(view(&h)));
    assert_eq!(app.items().len(), 7);
    assert_eq!(app.selected(), Some(Item::Lead(3)));
    assert_eq!(app.project_of(app.selected().unwrap()), Some("epsilon"));
}

#[test]
fn a_failed_refresh_keeps_the_screen_and_says_why() {
    let h = fixture();
    let mut app = app(&h);
    app.update(Err("beagle scout list: timed out".to_owned()));
    let s = screen(&app, 130, 32);
    assert!(s.contains("5 projects"), "the last view stays:\n{s}");
    assert!(s
        .lines()
        .last()
        .unwrap()
        .contains("✗ refresh failed: beagle scout list: timed out"));
    app.update(Ok(view(&h)));
    assert_eq!(app.status, None, "the next good build clears it");
}

#[test]
fn r_refreshes_and_says_so_until_the_build_lands() {
    let h = fixture();
    let mut app = app(&h);
    assert_eq!(app.apply(Action::Reload), Effect::Reload);
    assert!(screen(&app, 130, 32)
        .lines()
        .last()
        .unwrap()
        .contains("⟳ refreshing…"));
    app.update(Ok(view(&h)));
    assert_eq!(app.status, None);
}

#[test]
fn before_the_first_build_it_says_it_is_reading() {
    let s = screen(&App::default(), 80, 12);
    assert!(s.contains("Reading the crew…"), "{s}");
}

#[test]
fn help_lists_the_keys() {
    let h = fixture();
    let mut app = app(&h);
    app.apply(Action::ToggleHelp);
    let s = screen(&app, 130, 32);
    assert!(
        s.contains("refresh now") && s.contains("quit (ctrl-c too)"),
        "{s}"
    );
}
