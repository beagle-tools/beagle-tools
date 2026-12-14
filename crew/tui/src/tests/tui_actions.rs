//! The TUI's actions: each job against crew's fakes (what it does and the
//! audit line it writes), and the keys around them (what asks first, what
//! is refused, the confirm pane).

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::lead::H;
use super::status::fixture;
use super::tui_data::view;
use crate::lead::Actor;
use crate::ports::SandboxRun;
use crate::tui::act::Job;
use crate::tui::app::{App, Effect};
use crate::tui::keys::Action;
use crate::worker::{self, Worker};

fn job(h: &H, job: &Job) -> Result<Vec<String>, String> {
    h.run(Actor::User, |c| c.tui_job(job))
}

/// `(action, project, result)` of the audit lines written after `from`.
fn audit_since(h: &H, from: usize) -> Vec<(String, String, String)> {
    crate::audit::read(&h.state())[from..]
        .iter()
        .map(|l| (l.action.clone(), l.project.clone(), l.result.clone()))
        .collect()
}

fn audit_len(h: &H) -> usize {
    crate::audit::read(&h.state()).len()
}

fn has(lines: &[(String, String, String)], action: &str, project: &str) -> bool {
    lines
        .iter()
        .any(|(a, p, r)| a == action && p == project && r == "ok")
}

#[test]
fn stop_start_and_fresh_are_crews_own_calls_and_are_audited() {
    let h = fixture();
    let n = audit_len(&h);
    job(&h, &Job::Stop("alpha".into())).unwrap();
    assert!(has(&audit_since(&h, n), "lead.stop", "alpha"));
    assert_eq!(view(&h).status.projects[0].lead.state, "stopped");

    let n = audit_len(&h);
    let report = job(&h, &Job::Start("alpha".into())).unwrap();
    assert!(
        has(&audit_since(&h, n), "lead.resume", "alpha"),
        "{report:?}"
    );
    assert_eq!(view(&h).status.projects[0].lead.state, "alive");

    let n = audit_len(&h);
    job(&h, &Job::Fresh("epsilon".into())).unwrap();
    assert!(has(&audit_since(&h, n), "lead.fresh", "epsilon"));
}

#[test]
fn jump_focuses_a_live_lead_and_refuses_a_dead_one() {
    let h = fixture();
    let window = h.record("alpha").rex.window_id;
    let report = job(&h, &Job::Jump(Some("alpha".into()))).unwrap();
    assert_eq!(report, ["alpha: its window is in front"]);
    assert_eq!(h.world.borrow().focused.last(), Some(&window));
    assert_eq!(h.world.borrow().shown.last(), Some(&window));

    // Rex's app can't be driven: say where to switch by hand.
    h.world.borrow_mut().remote_control_off = true;
    let report = job(&h, &Job::Jump(Some("alpha".into()))).unwrap();
    assert!(
        report[0].starts_with("Switch Rex to session `crew-test`"),
        "{report:?}"
    );

    let e = job(&h, &Job::Jump(Some("beta".into()))).unwrap_err();
    assert_eq!(e, "beta: not running; R resumes it");
    let e = job(&h, &Job::Jump(None)).unwrap_err();
    assert_eq!(e, "the manager: never started; R starts it");
}

#[test]
fn the_manager_starts_stops_and_restarts_fresh() {
    let h = fixture();
    let n = audit_len(&h);
    job(&h, &Job::StartManager).unwrap();
    job(&h, &Job::StopManager).unwrap();
    job(&h, &Job::FreshManager).unwrap();
    let lines = audit_since(&h, n);
    for action in ["manager.start", "manager.stop", "manager.fresh"] {
        assert!(has(&lines, action, ""), "{action}: {lines:?}");
    }
}

#[test]
fn stop_all_and_unstop() {
    let h = fixture();
    let n = audit_len(&h);
    job(&h, &Job::StopAll).unwrap();
    assert!(h.state().stop_latched());
    assert!(has(&audit_since(&h, n), "crew.stop_all", ""));
    let e = job(&h, &Job::Start("beta".into())).unwrap_err();
    assert!(e.contains("STOP"), "{e}");
    job(&h, &Job::Unstop).unwrap();
    assert!(!h.state().stop_latched());
    assert!(has(&audit_since(&h, n), "killswitch.off", ""));
}

#[test]
fn stopping_a_run_marks_it_asked_for_so_the_watcher_leaves_it() {
    let h = fixture();
    let mut rec = h.record("alpha");
    let w = Worker {
        sandbox_id: "fix-3f9a".to_owned(),
        status: worker::RUNNING.to_owned(),
        ..Worker::default()
    };
    worker::set_workers(&mut rec, &[w]);
    h.state().write_lead(&rec).unwrap();
    let n = audit_len(&h);
    let run = |id: &str| Job::StopRun {
        project: "alpha".into(),
        id: id.into(),
    };
    assert_eq!(
        job(&h, &run("fix-3f9a")).unwrap(),
        ["alpha: sandbox run fix-3f9a stopped"]
    );
    assert_eq!(h.world.borrow().sandboxes_stopped, ["fix-3f9a"]);
    let w = &worker::workers(&h.record("alpha"))[0];
    assert_eq!(w.stop_requested.as_deref(), Some("crew tui"));
    let line = crate::audit::read(&h.state())[n].clone();
    assert_eq!(
        (line.action.as_str(), line.actor.kind.as_str()),
        ("worker.stop", "user")
    );
    assert_eq!(line.detail["by"], "crew tui");
    assert_eq!(
        job(&h, &run("nope-0000")).unwrap_err(),
        "alpha: no sandbox run nope-0000"
    );
}

/// The app on the fixture, the cursor on `project`'s lead row (or the
/// manager).
fn on(h: &H, project: Option<&str>) -> App {
    let mut app = App::default();
    app.update(Ok(view(h)));
    let items = app.items();
    app.sel = items
        .iter()
        .position(|&i| match (i, project) {
            (crate::tui::app::Item::Lead(_), Some(p)) => app.project_of(i) == Some(p),
            (crate::tui::app::Item::Manager, None) => true,
            _ => false,
        })
        .unwrap();
    app
}

fn confirm_title(app: &App) -> &str {
    app.confirm.as_ref().map_or("", |c| c.title.as_str())
}

fn footer(app: &App) -> &str {
    app.status.as_ref().map_or("", |(m, _)| m.as_str())
}

#[test]
fn keys_ask_first_or_say_why_not() {
    let h = fixture();
    let mut alpha = on(&h, Some("alpha"));
    assert_eq!(
        alpha.apply(Action::Jump),
        Effect::Run(Job::Jump(Some("alpha".into())))
    );
    assert_eq!(alpha.apply(Action::Start), Effect::None);
    assert_eq!(footer(&alpha), "alpha is alive: t jumps to it");
    alpha.apply(Action::Stop);
    assert_eq!(confirm_title(&alpha), "STOP ALPHA");
    assert_eq!(
        alpha.confirm_key(None),
        Effect::None,
        "other keys keep asking"
    );
    assert!(alpha.confirm.is_some());
    assert_eq!(alpha.confirm_key(Some(false)), Effect::None);
    assert!(alpha.confirm.is_none(), "n cancels");
    alpha.apply(Action::Stop);
    assert_eq!(
        alpha.confirm_key(Some(true)),
        Effect::Run(Job::Stop("alpha".into()))
    );

    let mut beta = on(&h, Some("beta"));
    beta.apply(Action::Jump);
    assert_eq!(footer(&beta), "beta isn't running: R starts or resumes it");
    beta.apply(Action::Stop);
    assert_eq!(footer(&beta), "beta isn't running");
    beta.apply(Action::Start);
    assert_eq!(confirm_title(&beta), "RESUME BETA");
    assert_eq!(
        beta.confirm_key(Some(true)),
        Effect::Run(Job::Start("beta".into()))
    );

    let mut gamma = on(&h, Some("gamma"));
    gamma.apply(Action::Fresh);
    assert_eq!(footer(&gamma), "gamma has never run: R starts it");
    gamma.apply(Action::Start);
    assert_eq!(confirm_title(&gamma), "START GAMMA");

    let mut manager = on(&h, None);
    manager.apply(Action::Start);
    assert_eq!(confirm_title(&manager), "START THE MANAGER");
    assert_eq!(
        manager.confirm_key(Some(true)),
        Effect::Run(Job::StartManager)
    );
}

#[test]
fn stop_all_is_red_and_stop_gates_starting() {
    let h = fixture();
    let mut app = on(&h, Some("beta"));
    app.apply(Action::Unstop);
    assert_eq!(footer(&app), "STOP isn't set");
    app.apply(Action::StopAll);
    let c = app.confirm.clone().unwrap();
    assert!(c.danger && c.title == "STOP EVERYTHING", "{c:?}");
    assert_eq!(app.confirm_key(Some(true)), Effect::Run(Job::StopAll));

    h.state().set_stop(0, "user").unwrap();
    let mut app = on(&h, Some("beta"));
    app.apply(Action::Start);
    assert_eq!(
        footer(&app),
        "STOP is set: nothing starts until u clears it"
    );
    app.apply(Action::Unstop);
    assert_eq!(app.confirm_key(Some(true)), Effect::Run(Job::Unstop));
}

#[test]
fn one_action_at_a_time() {
    let h = fixture();
    let mut app = on(&h, Some("alpha"));
    app.busy = Some("stopping beta".to_owned());
    assert_eq!(app.apply(Action::Jump), Effect::None);
    assert_eq!(footer(&app), "wait: stopping beta is still running");
}

#[test]
fn s_on_the_workers_tab_stops_the_selected_run() {
    let h = fixture();
    let mut rec = h.record("alpha");
    let w = Worker {
        sandbox_id: "fix-3f9a".to_owned(),
        run_dir: "/runs/fix-3f9a".to_owned(),
        status: worker::RUNNING.to_owned(),
        ..Worker::default()
    };
    worker::set_workers(&mut rec, &[w]);
    h.state().write_lead(&rec).unwrap();
    let mut app = on(&h, Some("alpha"));
    app.apply(Action::Open);
    app.apply(Action::Tab(4));
    app.apply(Action::Stop);
    assert_eq!(confirm_title(&app), "STOP RUN fix-3f9a");
    let want = Job::StopRun {
        project: "alpha".into(),
        id: "fix-3f9a".into(),
    };
    assert_eq!(app.confirm_key(Some(true)), Effect::Run(want));

    // A run that already stopped: s stops the lead instead.
    h.world.borrow_mut().sandbox_states.insert(
        "/runs/fix-3f9a".into(),
        SandboxRun {
            status: "stopped".to_owned(),
            ..SandboxRun::default()
        },
    );
    app.update(Ok(view(&h)));
    app.apply(Action::Stop);
    assert_eq!(confirm_title(&app), "STOP ALPHA");
}

#[test]
fn the_confirm_pane_is_drawn_over_the_screen() {
    let h = fixture();
    let mut app = on(&h, Some("alpha"));
    app.apply(Action::Stop);
    let mut term = Terminal::new(TestBackend::new(120, 32)).unwrap();
    term.draw(|f| crate::tui::view::draw(f, &app)).unwrap();
    let buf = term.backend().buffer().clone();
    let s: String = (0..32)
        .map(|y| {
            (0..120)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
                + "\n"
        })
        .collect();
    assert!(s.contains("╭ STOP ALPHA"), "{s}");
    assert!(s.contains("Asks the lead to write its handoff"), "{s}");
    assert!(s.contains(" y  yes    n  cancel"), "{s}");
}
