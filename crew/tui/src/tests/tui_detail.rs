//! A lead's detail on the status fixture: Overview (tasks, next steps),
//! Log (follow and scroll), Session (what is captured, and when), Workers
//! (runs, `v`, copying a PR), and leaving it.

use std::path::PathBuf;

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::lead::H;
use super::status::fixture;
use super::tui_data::view;
use crate::ports::SandboxRun;
use crate::tui::app::{App, Effect};
use crate::tui::keys::Action;
use crate::tui::open::Tab;
use crate::tui::view::draw;
use crate::worker::{self, Worker};

fn screen(app: &App) -> String {
    let (w, h) = (130, 34);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    let buf = term.backend().buffer().clone();
    (0..h)
        .map(|y| {
            let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_owned()).collect();
            line.trim_end().to_owned() + "\n"
        })
        .collect()
}

/// The fixture, with alpha's 04 handed off and two sandbox workers.
fn crew() -> H {
    let h = fixture();
    let task = h.fx.path("store/alpha/tasks/04-pick-runtime.md");
    let text = std::fs::read_to_string(&task).unwrap();
    let text = text.replace("status = \"todo\"", "status = \"blocked\"")
        + "\n## Outcome\n\nNot yet.\n\n## Next steps\n\n- Ask Matt: **podman** or docker?\n";
    std::fs::write(&task, text).unwrap();
    let three = h.fx.path("store/alpha/tasks/03-add-retry.md");
    let text = std::fs::read_to_string(&three).unwrap()
        + "\n## Next steps\n\n<Filled in when the task closes or work pauses.>\n";
    std::fs::write(&three, text).unwrap();

    let mut rec = h.record("alpha");
    let worker = |id: &str| Worker {
        sandbox_id: id.to_owned(),
        task: "03-add-retry".to_owned(),
        run_dir: format!("/runs/{id}"),
        status: worker::RUNNING.to_owned(),
        attempts: 1,
        budget_usd: 5.0,
        started_at: "2026-12-11T13:40:00Z".to_owned(),
        ..Worker::default()
    };
    worker::set_workers(&mut rec, &[worker("fix-3f9a"), worker("docs-7c1e")]);
    h.state().write_lead(&rec).unwrap();
    h.world.borrow_mut().sandbox_states.insert(
        PathBuf::from("/runs/fix-3f9a"),
        SandboxRun {
            status: "running".to_owned(),
            attempt: 2,
            prs: vec!["https://github.com/acme/widgets/pull/12".to_owned()],
            checkpoint: Some("/runs/fix-3f9a/checkpoint.md".to_owned()),
            ..SandboxRun::default()
        },
    );
    h
}

/// The app on `h`'s view with alpha's detail open from its waiting row.
fn opened(h: &H) -> App {
    let mut app = App {
        half_page: 2,
        ..App::default()
    };
    app.update(Ok(view(h)));
    app.apply(Action::Open);
    app
}

#[test]
fn overview_shows_the_lead_its_tasks_and_the_next_steps() {
    let h = crew();
    let app = opened(&h);
    let open = app.open.as_ref().unwrap();
    assert_eq!((open.project.as_str(), open.tab), ("alpha", Tab::Overview));
    let s = screen(&app);
    assert!(
        s.contains(" alpha ● alive  Overview │ Log │ Session │ Workers"),
        "{s}"
    );
    assert!(s.contains("opus · effort high"), "{s}");
    assert!(
        s.contains("restarts 0") && s.contains("window alpha · 03 add-retry"),
        "{s}"
    );
    // Opened on the waiting row's task, with its question and handoff.
    let row = s
        .lines()
        .find(|l| l.contains("04 Pick a container runtime"))
        .unwrap();
    assert!(row.contains("▶") && row.contains("blocked"), "{s}");
    assert!(row.contains("Which container runtime"), "{s}");
    assert!(
        s.contains("04 · Next steps") && s.contains("Ask Matt: podman or docker?"),
        "{s}"
    );
    assert!(s.lines().last().unwrap().contains("j/k:task"), "{s}");
}

#[test]
fn a_narrow_terminal_drops_the_model_rather_than_overprint_the_tabs() {
    let h = crew();
    let app = opened(&h);
    let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let buf = term.backend().buffer().clone();
    let tabs: String = (0..60).map(|x| buf[(x, 1)].symbol().to_owned()).collect();
    assert_eq!(
        tabs.trim_end(),
        " alpha ● alive  Overview │ Log │ Session │ Workers"
    );
}

#[test]
fn a_placeholder_handoff_is_not_written_yet() {
    let h = crew();
    let mut app = opened(&h);
    app.apply(Action::Up);
    let s = screen(&app);
    assert!(
        s.contains("03 · Next steps") && s.contains("(not written yet)"),
        "{s}"
    );
}

#[test]
fn the_log_follows_until_scrolled_up() {
    let h = crew();
    let mut app = opened(&h);
    app.apply(Action::Tab(2));
    let s = screen(&app);
    assert!(s.contains("Log · following"), "{s}");
    let newest = s
        .lines()
        .position(|l| l.contains("tests pass, opening the PR"));
    let older = s.lines().position(|l| l.contains("working → blocked"));
    assert!(older < newest, "newest at the bottom:\n{s}");
    app.apply(Action::Up);
    let s = screen(&app);
    assert!(s.contains("Log · 1 newer below (G follows)"), "{s}");
    assert!(!s.contains("tests pass, opening the PR"), "{s}");
    app.apply(Action::Bottom);
    assert!(screen(&app).contains("Log · following"));
}

#[test]
fn the_session_tab_captures_only_a_live_leads_pane() {
    let h = crew();
    let mut app = opened(&h);
    assert_eq!(app.capture_target(), None, "not on the Session tab");
    app.apply(Action::Tab(3));
    let rec = h.record("alpha");
    assert_eq!(
        app.capture_target(),
        Some((rec.rex.session_id.clone(), rec.rex.block_id.clone()))
    );
    assert!(screen(&app).contains("capturing…"));
    app.session = Some(Ok("● Reading the task\n> next step".to_owned()));
    let s = screen(&app);
    assert!(
        s.contains("● Reading the task") && s.contains("> next step"),
        "{s}"
    );
    assert_eq!(
        app.apply(Action::Copy),
        Effect::Copy("● Reading the task\n> next step".into())
    );
    assert_eq!(
        app.apply(Action::CopyId),
        Effect::Copy(rec.session_id.clone())
    );

    // beta's lead is dead: nothing to capture.
    app.apply(Action::Back);
    app.apply(Action::Down);
    app.apply(Action::Open);
    assert_eq!(app.open.as_ref().unwrap().project, "beta");
    app.apply(Action::Tab(3));
    assert_eq!(app.capture_target(), None);
    assert!(screen(&app).contains("The lead is dead: there is no pane to show."));
}

#[test]
fn workers_list_runs_and_open_their_log_and_pr() {
    let h = crew();
    let mut app = opened(&h);
    assert_eq!(
        app.apply(Action::RunLog),
        Effect::None,
        "v needs the Workers tab"
    );
    app.apply(Action::Tab(4));
    let s = screen(&app);
    let run = s
        .lines()
        .find(|l| l.contains("fix-3f9a") && l.contains("running"))
        .unwrap();
    assert!(
        run.contains("▶") && run.contains("$5") && run.contains("12-11 13:40"),
        "{s}"
    );
    assert!(
        s.contains("crew: running · attempt 1") && s.contains("run: running · attempt 2"),
        "{s}"
    );
    assert!(s.contains("https://github.com/acme/widgets/pull/12"), "{s}");
    assert!(
        s.contains("checkpoint: /runs/fix-3f9a/checkpoint.md"),
        "{s}"
    );
    assert_eq!(
        app.apply(Action::RunLog),
        Effect::Pager(vec!["sandbox".into(), "logs".into(), "fix-3f9a".into()])
    );
    assert_eq!(
        app.apply(Action::CopyUrl),
        Effect::Copy("https://github.com/acme/widgets/pull/12".into())
    );
    app.apply(Action::Down);
    assert_eq!(app.apply(Action::CopyId), Effect::Copy("docs-7c1e".into()));
    assert_eq!(app.apply(Action::CopyUrl), Effect::None, "no PR, no URL");
    assert!(screen(&app).contains("run folder unreadable: /runs/docs-7c1e"));
}

#[test]
fn a_lead_without_workers_says_so() {
    let h = crew();
    let mut app = opened(&h);
    app.apply(Action::Back);
    app.apply(Action::Down);
    app.apply(Action::Open);
    app.apply(Action::Tab(4));
    assert!(screen(&app).contains("no sandbox workers"));
}

#[test]
fn back_returns_to_the_list_and_the_manager_has_no_detail() {
    let h = crew();
    let mut app = opened(&h);
    app.apply(Action::Back);
    assert!(app.open.is_none());
    assert!(screen(&app).contains("╭ Waiting on you"));
    app.apply(Action::Bottom);
    app.apply(Action::Open);
    assert!(app.open.is_none());
    assert_eq!(
        app.status.as_ref().unwrap().0,
        "the manager has no detail view"
    );
}
