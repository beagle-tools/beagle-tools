//! The action keys against temp run folders: the traffic tab with `d` /
//! `a`, `s` stop, `R` resume, `o` scout, and refresh keeping the cursor.

use std::fs;
use std::path::Path;

use super::app::{Effect, Tab};
use super::tests::{app, press, screen, seed, state, three_runs};
use crate::run::folder::Status;

fn access_log(home: &Path, id: &str, lines: &[&str]) {
    let path = home
        .join(".local/state/beagle/sandbox")
        .join(id)
        .join("logs/proxy-access.log");
    let mut text = lines.join("\n");
    text.push('\n');
    fs::write(path, text).unwrap();
}

pub(super) const OK: &str = r#"{"time":"2026-12-10T11:58:00Z","method":"CONNECT","host":"api.github.com","port":"443","status":"200","req_bytes":512,"reply_bytes":4096,"result":"TCP_TUNNEL"}"#;
pub(super) const DENIED: &str = r#"{"time":"2026-12-10T11:59:00Z","method":"CONNECT","host":"evil.example.com","port":"443","status":"403","req_bytes":200,"reply_bytes":0,"result":"TCP_DENIED"}"#;

#[test]
fn the_traffic_tab_shows_rows_live_and_d_blocks_the_row_host() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    access_log(home.path(), "fix-retry-3f9a", &[OK]);
    let mut app = app(home.path());
    assert_eq!(press(&mut app, 'n'), Effect::None);
    assert_eq!(app.open.as_ref().unwrap().tab, Tab::Traffic);
    access_log(home.path(), "fix-retry-3f9a", &[OK, DENIED]);
    assert!(app.poll_traffic(), "the new line arrives");
    let text = screen(&mut app, 120, 10);
    assert!(
        text.contains("traffic · 1 allowed · 1 denied · following"),
        "{text}"
    );
    assert!(text.contains("api.github.com"), "{text}");
    assert!(
        text.contains("▶ 2026-12-10T11:59:00Z  CONNECT  evil.example.com"),
        "{text}"
    );
    assert!(text.contains("DENIED"), "{text}");

    press(&mut app, 'd');
    let confirm = app.confirm.clone().unwrap();
    assert_eq!(confirm.title, "BLOCK");
    assert_eq!(
        confirm.job.args,
        [
            "sandbox",
            "net",
            "fix-retry-3f9a",
            "block",
            "evil.example.com"
        ]
    );
    assert!(screen(&mut app, 120, 14).contains("Block evil.example.com in sandbox fix-retry-3f9a?"));
    assert_eq!(
        app.confirm_key(None),
        Effect::None,
        "other keys keep asking"
    );
    assert!(
        matches!(app.confirm_key(Some(true)), Effect::Spawn(j) if j.what == "block evil.example.com")
    );

    press(&mut app, 'k');
    assert!(
        !app.open.as_ref().unwrap().follow,
        "moving up stops following"
    );
    press(&mut app, 'a');
    assert_eq!(
        app.confirm.take().unwrap().job.args,
        [
            "sandbox",
            "net",
            "fix-retry-3f9a",
            "allow",
            "api.github.com"
        ]
    );
}

#[test]
fn block_needs_the_traffic_tab_and_a_live_sandbox() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    access_log(home.path(), "add-docs-77c1", &[OK]);
    let mut app = app(home.path());
    press(&mut app, 'd');
    assert!(app.confirm.is_none());
    press(&mut app, 'j');
    press(&mut app, 'n');
    press(&mut app, 'd');
    assert!(app.confirm.is_none(), "the proxy is gone with the run");
    assert!(app.status.as_ref().unwrap().0.contains("only runs while"));
}

#[test]
fn s_stops_a_running_run_after_a_yes() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let mut app = app(home.path());
    press(&mut app, 's');
    assert_eq!(app.confirm.as_ref().unwrap().title, "STOP");
    assert_eq!(app.confirm_key(Some(false)), Effect::None);
    assert!(app.confirm.is_none(), "n cancels");
    press(&mut app, 's');
    match app.confirm_key(Some(true)) {
        Effect::Spawn(job) => assert_eq!(job.args, ["sandbox", "stop", "fix-retry-3f9a"]),
        other => panic!("{other:?}"),
    }
    // An orphan can be stopped (stop tears it down); an ended run can't.
    press(&mut app, 'G');
    press(&mut app, 's');
    assert!(app.confirm.take().unwrap().body[2].contains("runner is gone"));
    press(&mut app, 'k');
    press(&mut app, 's');
    assert!(app.confirm.is_none());
    assert!(app
        .status
        .as_ref()
        .unwrap()
        .0
        .contains("already ended (done)"));
}

#[test]
fn shift_r_resumes_a_stopped_run_detached_and_refuses_the_rest() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let mut app = app(home.path());
    press(&mut app, 'R');
    assert!(app.status.as_ref().unwrap().0.contains("still running"));
    press(&mut app, 'j');
    press(&mut app, 'R');
    let confirm = app.confirm.clone().unwrap();
    assert_eq!(
        confirm.body[0],
        "Resume sandbox add-docs-77c1 as attempt 3?"
    );
    assert_eq!(
        confirm.job.args,
        ["sandbox", "resume", "add-docs-77c1", "--detach"]
    );
    app.confirm = None;
    press(&mut app, 'j');
    press(&mut app, 'R');
    assert!(app.status.as_ref().unwrap().0.contains("is done"));
    press(&mut app, 'j');
    press(&mut app, 'R');
    assert!(app.status.as_ref().unwrap().0.contains("lost its runner"));
}

#[test]
fn o_shows_the_runs_scout_project_and_q_quits() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let mut app = app(home.path());
    assert_eq!(
        press(&mut app, 'o'),
        Effect::Scout("sandbox-fix-retry-3f9a".to_owned(), None)
    );
    assert_eq!(press(&mut app, 'q'), Effect::Quit);
}

#[test]
fn o_shows_the_leads_project_and_task_when_the_run_reports_into_one() {
    let home = tempfile::tempdir().unwrap();
    let mut s = state(
        "lead-run-1a2b",
        Status::Running,
        None,
        "2026-12-10T11:00:00Z",
        "2026-12-10T11:01:00Z",
    );
    s.scout_project = Some("alpha".into());
    s.scout_task = Some("03-add-api".into());
    seed(home.path(), &s, "Lead run", &[]);
    let mut app = app(home.path());
    assert_eq!(
        press(&mut app, 'o'),
        Effect::Scout("alpha".to_owned(), Some("03-add-api".to_owned()))
    );
}

#[test]
fn refresh_keeps_the_cursor_on_the_same_run() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let mut app = app(home.path());
    press(&mut app, 'j');
    let mut newer = state(
        "newer-1111",
        Status::Stopped,
        Some("budget"),
        "2026-12-10T11:45:00Z",
        "2026-12-10T11:50:00Z",
    );
    newer.max_usd = 5.0;
    seed(home.path(), &newer, "Newer", &[]);
    app.refresh();
    assert_eq!(app.selected().unwrap().id, "add-docs-77c1");
    assert_eq!(
        app.rows[0].health.label(),
        "stopped",
        "budget is a limit stop"
    );
}
