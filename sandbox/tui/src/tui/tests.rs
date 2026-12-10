//! The TUI against temp run folders: snapshots of the list and the detail
//! (ratatui's `TestBackend`), and every action key's confirm and command.

use std::fs;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use time::macros::datetime;
use time::OffsetDateTime;

use super::actions_tests::{DENIED, OK};
use super::app::{App, Effect};
use super::keys::map_key;
use super::traffic::Feed;
use super::view;
use crate::run::folder::{State, Status};

/// The live runner's pid in these tests.
pub(super) const LIVE: u32 = 4242;

pub(super) fn clock() -> OffsetDateTime {
    datetime!(2026-12-10 12:00:00 UTC)
}

pub(super) fn alive(pid: u32) -> bool {
    pid == LIVE
}

/// A run folder under `home` with `state`, a plan titled `title`, and
/// `log` as its `runner.log`.
pub(super) fn seed(home: &Path, state: &State, title: &str, log: &[&str]) {
    let root = home.join(".local/state/beagle/sandbox").join(&state.id);
    fs::create_dir_all(root.join("logs")).unwrap();
    let run = format!(
        "id = \"{}\"\nplan = \"{title}.md\"\nrepo = \"acme/widgets\"\nattempt = {}\nimage = \"img\"\n",
        state.id, state.attempt
    );
    fs::write(root.join("run.toml"), run).unwrap();
    let plan = format!(
        "+++\ntitle = \"{title}\"\n+++\n\n## PRs\n- 01-extract-client: move the client\n- 02-backoff: add backoff\n\n## Network\n"
    );
    fs::write(root.join("plan.md"), plan).unwrap();
    fs::write(
        root.join("state.json"),
        serde_json::to_string(state).unwrap(),
    )
    .unwrap();
    let mut text = String::new();
    for l in log {
        text.push_str("2026-12-10T11:59:00Z ");
        text.push_str(l);
        text.push('\n');
    }
    fs::write(root.join("logs/runner.log"), text).unwrap();
}

pub(super) fn state(
    id: &str,
    status: Status,
    reason: Option<&str>,
    started: &str,
    updated: &str,
) -> State {
    State {
        id: id.to_owned(),
        status,
        stop_reason: reason.map(str::to_owned),
        started: started.to_owned(),
        updated: updated.to_owned(),
        attempt: 1,
        max_rounds: 10,
        max_usd: 5.0,
        ..State::default()
    }
}

/// Three runs: one running, one blocked on its second attempt, one done;
/// plus one whose runner died.
pub(super) fn three_runs(home: &Path) {
    let mut running = state(
        "fix-retry-3f9a",
        Status::Running,
        None,
        "2026-12-10T11:30:00Z",
        "2026-12-10T11:59:00Z",
    );
    running.pid = LIVE;
    running.round = 3;
    running.cost_usd = 1.25;
    seed(
        home,
        &running,
        "Fix the retry loop",
        &["round 3 of 10 started"],
    );

    let mut blocked = state(
        "add-docs-77c1",
        Status::Stopped,
        Some("blocked_auth"),
        "2026-12-10T09:00:00Z",
        "2026-12-10T09:20:00Z",
    );
    blocked.attempt = 2;
    blocked.elapsed_before = 600;
    blocked.round = 4;
    blocked.cost_usd = 2.1;
    seed(
        home,
        &blocked,
        "Write the API docs",
        &["stopped: blocked_auth, exit 10"],
    );

    let mut done = state(
        "old-lint-0b2e",
        Status::Stopped,
        Some("done"),
        "2026-12-10T08:00:00Z",
        "2026-12-10T08:45:00Z",
    );
    done.round = 6;
    done.cost_usd = 3.5;
    seed(home, &done, "Lint clean-up", &["stopped: done, exit 0"]);

    let mut orphan = state(
        "crash-9d00",
        Status::Running,
        None,
        "2026-12-10T07:00:00Z",
        "2026-12-10T07:05:00Z",
    );
    orphan.pid = 99;
    orphan.round = 1;
    seed(home, &orphan, "Crashy plan", &["round 1 of 10 started"]);
}

pub(super) fn app(home: &Path) -> App {
    App::new(home.to_path_buf(), clock, alive)
}

pub(super) fn press(app: &mut App, c: char) -> Effect {
    app.apply(map_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)))
}

/// The screen as text, one line per row, trailing blanks trimmed.
pub(super) fn screen(app: &mut App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| view::draw(f, app)).unwrap();
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_owned()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[test]
fn the_list_shows_every_run_newest_first() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let mut app = app(home.path());
    let want = "\
╭ sandboxes · 4 runs · 1 live ─────────────────────────────────────────────────────────────────────────────────────────╮
│  ID             PLAN               STATUS   ATT ROUND SPEND / BUDGET  RUNTIME LAST EVENT                             │
│▶ fix-retry-3f9a Fix the retry loop running  1   3/10  $1.25 / $5.00   30m00s  round 3 of 10 started                  │
│  add-docs-77c1  Write the API docs blocked  2   4/10  $2.10 / $5.00   30m00s  stopped: blocked_auth, exit 10         │
│  old-lint-0b2e  Lint clean-up      done     1   6/10  $3.50 / $5.00   45m00s  stopped: done, exit 0                  │
│  crash-9d00     Crashy plan        orphaned 1   1/10  $0.00 / $5.00   5m00s   round 1 of 10 started                  │
│                                                                                                                      │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
 enter:open  n:traffic  s:stop  R:resume  o:scout  r:reload  y/i:copy  q:quit  ?:help
";
    assert_eq!(screen(&mut app, 120, 9), want);
}

#[test]
fn no_runs_says_how_to_start_one() {
    let home = tempfile::tempdir().unwrap();
    let mut app = app(home.path());
    let text = screen(&mut app, 80, 6);
    assert!(text.contains("No sandboxes yet."), "{text}");
    assert!(
        text.contains("beagle sandbox run <plan> --detach"),
        "{text}"
    );
}

#[test]
fn the_detail_shows_status_stack_checkpoint_and_log() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let root = home
        .path()
        .join(".local/state/beagle/sandbox/add-docs-77c1");
    fs::write(
        root.join("checkpoint.md"),
        "+++\nsandbox = \"add-docs-77c1\"\nprs = [\"#101 01-extract-client\", \"#102 02-backoff (WIP)\"]\n+++\n\n## Done\n- moved the client\n\n## Blocked by\n- the token expired\n",
    )
    .unwrap();
    fs::write(
        root.join("status.json"),
        r#"{"heartbeat":"2026-12-10T11:59:30Z","task":{"id":"02-backoff","title":"Backoff","status":"working"},"tasks":[1,3],"scout_project":"sandbox-add-docs-77c1"}"#,
    )
    .unwrap();
    let mut app = app(home.path());
    press(&mut app, 'j');
    app.apply(map_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    let text = screen(&mut app, 120, 24);
    for want in [
        "‹ add-docs-77c1 Write the API docs",
        " overview ",
        "status    blocked (blocked_auth)",
        "attempt   2",
        "heartbeat 30s ago",
        "round     4/10 · 0 turns",
        "spend     $2.10 / $5.00",
        "task      02-backoff (working)",
        "tasks     1/3 closed",
        "scout     sandbox-add-docs-77c1",
        "1. #101 01-extract-client",
        "2. #102 02-backoff (WIP)",
        "Done",
        "moved the client",
        "the token expired",
        "stopped: blocked_auth, exit 10",
        "esc:back",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    assert!(
        !text.contains("sandbox = "),
        "frontmatter is hidden:\n{text}"
    );
}

#[test]
fn without_prs_in_the_checkpoint_the_plans_stack_shows_as_planned() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let mut app = app(home.path());
    press(&mut app, 'n');
    app.apply(map_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
    let text = screen(&mut app, 120, 24);
    assert!(text.contains("PR stack (planned)"), "{text}");
    assert!(
        text.contains("1. 01-extract-client: move the client"),
        "{text}"
    );
    assert!(text.contains("no checkpoint yet"), "{text}");
}

#[test]
fn the_feed_holds_back_a_partial_line_and_restarts_after_truncation() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("logs")).unwrap();
    let log = dir.path().join("logs/proxy-access.log");
    fs::write(&log, format!("{OK}\n{{\"host\":")).unwrap();
    let mut feed = Feed::new(dir.path());
    assert!(feed.poll());
    assert_eq!(feed.lines.len(), 1);
    assert_eq!(feed.lines[0].host.as_deref(), Some("api.github.com"));
    fs::write(
        &log,
        format!("{OK}\n{{\"host\":\"x.example.com\"}}\nnot json\n"),
    )
    .unwrap();
    assert!(feed.poll());
    assert_eq!(feed.lines.len(), 3);
    assert_eq!(feed.lines[1].host.as_deref(), Some("x.example.com"));
    assert!(feed.lines[2].text.starts_with("? not json"));
    assert_eq!(feed.lines[2].host, None);
    fs::write(&log, format!("{DENIED}\n")).unwrap();
    assert!(feed.poll(), "a shorter log is read again from the start");
    assert_eq!(feed.lines.len(), 1);
    assert!(!feed.lines[0].allowed);
}

#[test]
fn a_live_stack_json_is_the_pr_stack() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let out = home
        .path()
        .join(".local/state/beagle/sandbox/fix-retry-3f9a/out");
    fs::create_dir_all(&out).unwrap();
    fs::write(
        out.join("stack.json"),
        r#"{"sandbox":"fix-retry-3f9a","prs":[{"name":"01-extract-client","branch":"sandbox/fix-retry-3f9a/01-extract-client","number":101,"url":"https://github.com/acme/widgets/pull/101"}]}"#,
    )
    .unwrap();
    let detail = super::data::detail(home.path(), "fix-retry-3f9a", 5);
    assert_eq!(detail.stack, ["#101 01-extract-client"], "{detail:?}");
    assert!(!detail.stack_planned);
}
