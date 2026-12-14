//! The Audit tab: switching to it, its filters (time window, project,
//! text), the table and a record in full, and its loader on a temp state
//! folder.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::json;

use super::status::{fixture, T0};
use super::tui_data::view;
use crate::audit::{ActorView, Line};
use crate::state::StateDir;
use crate::tui::app::{App, Effect};
use crate::tui::audit_tab::Window;
use crate::tui::keys::Action;

fn actor(kind: &str, project: Option<&str>) -> ActorView {
    ActorView {
        kind: kind.to_owned(),
        project: project.map(str::to_owned),
        session: None,
    }
}

fn line(at: i64, action: &str, result: &str, who: ActorView, project: &str) -> Line {
    let mut l = Line::new(at, action, result, who);
    l.project = project.to_owned();
    l
}

/// Four lines, newest first, as the loader hands them over.
fn lines() -> Vec<Line> {
    let mut stop = line(T0 - 60, "lead.stop", "ok", actor("user", None), "alpha");
    stop.detail = json!({ "now": false });
    vec![
        stop,
        line(
            T0 - 600,
            "brain.write",
            "ok",
            actor("lead", Some("alpha")),
            "alpha",
        ),
        line(
            T0 - 900,
            "limit.refused",
            "refused",
            actor("manager", None),
            "beta",
        ),
        line(T0 - 4000, "crew.stop_all", "ok", actor("user", None), ""),
    ]
}

fn audit_app() -> App {
    let h = fixture();
    let mut app = App {
        half_page: 2,
        ..App::default()
    };
    app.update(Ok(view(&h)));
    app.apply(Action::NextTab);
    app.audit.lines = Some(Ok(lines()));
    app
}

fn actions(app: &App) -> Vec<&str> {
    app.audit_lines()
        .iter()
        .map(|l| l.action.as_str())
        .collect()
}

fn screen(app: &App) -> String {
    let (w, h) = (130, 30);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| crate::tui::view::draw(f, app)).unwrap();
    let buf = term.backend().buffer().clone();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
                + "\n"
        })
        .collect()
}

#[test]
fn tab_and_the_number_keys_switch_between_crew_and_audit() {
    let mut app = audit_app();
    assert!(app.on_audit);
    app.apply(Action::Tab(1));
    assert!(!app.on_audit);
    app.apply(Action::Tab(2));
    assert!(app.on_audit);
    app.apply(Action::Back);
    assert!(!app.on_audit, "esc goes back to the crew");
    // In a lead's detail, Tab is that detail's tabs.
    app.apply(Action::Open);
    app.apply(Action::NextTab);
    assert!(!app.on_audit && app.open.is_some());
}

#[test]
fn the_table_is_newest_first_with_who_asked() {
    let app = audit_app();
    let s = screen(&app);
    assert!(
        s.contains(" Crew │ Audit") && s.contains("since 24h · project: all"),
        "{s}"
    );
    assert!(s.contains("╭ Audit · 4 actions"), "{s}");
    let stop = s.lines().find(|l| l.contains("lead.stop")).unwrap();
    for want in [
        "▶",
        "12-11 14:59 ",
        "user",
        "ok",
        "alpha",
        "{\"now\":false}",
    ] {
        assert!(stop.contains(want), "{want:?} in {stop}");
    }
    assert!(s.contains("lead:alpha") && s.contains("refused"), "{s}");
    assert!(s.find("lead.stop") < s.find("crew.stop_all"), "{s}");
    assert!(s.lines().last().unwrap().contains("f:since"), "{s}");
}

#[test]
fn the_audit_tab_needs_no_crew_view_and_keeps_its_time_narrow() {
    let mut app = App::default();
    app.apply(Action::NextTab);
    app.audit.lines = Some(Ok(lines()));
    let mut term = Terminal::new(TestBackend::new(60, 14)).unwrap();
    term.draw(|f| crate::tui::view::draw(f, &app)).unwrap();
    let buf = term.backend().buffer().clone();
    let s: String = (0..14)
        .map(|y| {
            (0..60)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
                + "\n"
        })
        .collect();
    assert!(!s.contains("Reading the crew"), "{s}");
    assert!(
        s.lines()
            .any(|l| l.contains("12-11 14:59") && l.contains("lead.stop")),
        "{s}"
    );
}

#[test]
fn slash_filters_on_any_text_and_esc_clears_it() {
    let mut app = audit_app();
    app.apply(Action::Search);
    assert!(app.audit.typing);
    for c in "STOP".chars() {
        app.type_query(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    assert_eq!(actions(&app), ["lead.stop", "crew.stop_all"]);
    assert!(screen(&app).contains("/STOP▏"));
    app.type_query(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.audit.typing);
    assert_eq!(actions(&app).len(), 2, "enter keeps the filter");
    // The actor's label matches too.
    app.audit.query = "lead:alpha".to_owned();
    assert_eq!(actions(&app), ["brain.write"]);
    app.apply(Action::Search);
    app.type_query(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(actions(&app).len(), 4, "esc clears it");
}

#[test]
fn p_keeps_one_project_and_f_cycles_the_window() {
    let mut app = audit_app();
    app.apply(Action::ProjectOnly);
    assert_eq!(app.audit.project.as_deref(), Some("alpha"));
    assert_eq!(actions(&app), ["lead.stop", "brain.write"]);
    assert!(screen(&app).contains("project: alpha"));
    app.apply(Action::ProjectOnly);
    assert_eq!(actions(&app).len(), 4, "p again shows every project");
    app.apply(Action::Bottom);
    app.apply(Action::ProjectOnly);
    assert_eq!(app.audit.project, None, "a crew-wide line has no project");
    assert!(app.status.is_some());

    assert_eq!(app.audit.window, Window::Day);
    for want in [Window::Week, Window::All, Window::Hour, Window::Day] {
        app.apply(Action::Since);
        assert_eq!(app.audit.window, want);
    }
    assert!(app.audit.lines.is_none(), "a new window is read again");
    assert!(screen(&app).contains("reading the audit log…"));
}

#[test]
fn enter_shows_the_record_and_keys_act_on_it() {
    let mut app = audit_app();
    app.apply(Action::Open);
    let s = screen(&app);
    assert!(
        s.contains("╭ Record") && s.contains("\"action\": \"lead.stop\""),
        "{s}"
    );
    app.apply(Action::Back);
    assert!(
        app.on_audit && !app.audit.detail,
        "esc closes the record first"
    );
    assert_eq!(app.apply(Action::CopyId), Effect::Copy("alpha".into()));
    assert_eq!(
        app.apply(Action::Scout),
        Effect::Pager(vec!["scout".into(), "show".into(), "alpha".into()])
    );
    assert_eq!(app.apply(Action::Stop), Effect::None);
    assert_eq!(
        app.status.as_ref().unwrap().0,
        "switch to the Crew tab (Tab) to act on a lead"
    );
}

#[test]
fn the_loader_reads_the_window_newest_first_rotated_files_too() {
    let dir = tempfile::tempdir().unwrap();
    let state = StateDir::new(dir.path());
    let old = line(
        T0 - 9 * 86_400,
        "lead.start",
        "ok",
        actor("user", None),
        "alpha",
    );
    let new = line(T0 - 60, "lead.stop", "ok", actor("user", None), "alpha");
    let text = |l: &Line| serde_json::to_string(l).unwrap() + "\n";
    std::fs::write(dir.path().join("audit.jsonl.1"), text(&old)).unwrap();
    std::fs::write(dir.path().join("audit.jsonl"), text(&new)).unwrap();
    let load = |w: Window| {
        let r = crate::tui::load_audit(state.clone(), w, || T0);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(lines) = r.latest() {
                return lines.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let acts = |ls: Vec<Line>| ls.into_iter().map(|l| l.action).collect::<Vec<_>>();
    assert_eq!(acts(load(Window::Week)), ["lead.stop"]);
    assert_eq!(acts(load(Window::All)), ["lead.stop", "lead.start"]);
}
