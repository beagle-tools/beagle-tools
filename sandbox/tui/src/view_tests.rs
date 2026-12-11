//! `sandbox::view` against temp run folders.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use time::macros::datetime;

use super::*;
use crate::run::folder::{State, Status};
use crate::run::stack::StackPr;

fn now() -> OffsetDateTime {
    datetime!(2026-12-10 12:00:00 UTC)
}

/// A run folder for `state` with a two-PR plan and a `runner.log`.
fn seed(home: &Path, state: &State, title: &str, log: &str) -> PathBuf {
    let root = home.join(".local/state/beagle/sandbox").join(&state.id);
    fs::create_dir_all(root.join("logs")).unwrap();
    fs::create_dir_all(root.join("out")).unwrap();
    let run = format!(
        "id = \"{}\"\nplan = \"plan.md\"\nrepo = \"acme/widgets\"\nattempt = {}\nimage = \"img\"\n",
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
    fs::write(
        root.join("logs/runner.log"),
        format!("2026-12-10T11:00:00Z round 1 of 10 started\n2026-12-10T11:59:00Z {log}\n"),
    )
    .unwrap();
    root
}

fn state(id: &str, status: Status, reason: Option<&str>, started: &str) -> State {
    State {
        id: id.to_owned(),
        status,
        stop_reason: reason.map(str::to_owned),
        started: started.to_owned(),
        updated: "2026-12-10T11:59:00Z".to_owned(),
        attempt: 1,
        round: 3,
        max_rounds: 10,
        cost_usd: 1.25,
        max_usd: 5.0,
        ..State::default()
    }
}

#[test]
fn runs_lists_newest_first_with_scrubbed_events() {
    let home = tempfile::tempdir().unwrap();
    let mut blocked = state(
        "add-docs-77c1",
        Status::Stopped,
        Some("blocked_auth"),
        "2026-12-10T11:00:00Z",
    );
    blocked.attempt = 2;
    blocked.detail = Some("401 with Authorization: Bearer sk-abc123".to_owned());
    seed(
        home.path(),
        &blocked,
        "Write the API docs",
        "claude: token=sk-live-123 rejected",
    );
    let done = state(
        "old-lint-0b2e",
        Status::Stopped,
        Some("done"),
        "2026-12-09T09:00:00Z",
    );
    seed(home.path(), &done, "Lint clean-up", "stopped: done, exit 0");

    let got = runs(home.path(), now());
    assert_eq!(got.len(), 2);
    let first = &got[0];
    assert_eq!(first.id, "add-docs-77c1");
    assert_eq!(first.title, "Write the API docs");
    assert_eq!(first.status, "blocked");
    assert!(!first.live);
    assert_eq!((first.attempt, first.round, first.max_rounds), (2, 3, 10));
    assert!((first.cost_usd - 1.25).abs() < f64::EPSILON);
    assert_eq!(first.started, "2026-12-10T11:00:00Z");
    assert!(
        !first.last_event.contains("sk-live-123"),
        "{}",
        first.last_event
    );
    let detail = first.detail.as_deref().unwrap();
    assert!(!detail.contains("sk-abc123"), "{detail}");
    assert_eq!(got[1].status, "done");
}

#[test]
fn a_live_run_whose_runner_is_gone_is_orphaned() {
    let home = tempfile::tempdir().unwrap();
    let mut s = state("gone-1a2b", Status::Running, None, "2026-12-10T11:00:00Z");
    s.pid = 0;
    seed(home.path(), &s, "Gone", "round 3 of 10 started");
    assert_eq!(runs(home.path(), now())[0].status, "orphaned");
}

#[test]
fn detail_has_checkpoint_stack_with_urls_and_traffic_tail() {
    let home = tempfile::tempdir().unwrap();
    let mut s = state(
        "fix-retry-3f9a",
        Status::Stopped,
        Some("done"),
        "2026-12-10T11:00:00Z",
    );
    s.stack = vec![StackPr {
        name: "01-extract-client".to_owned(),
        branch: "sandbox/fix-retry-3f9a/01-extract-client".to_owned(),
        number: 101,
        url: "https://github.com/acme/widgets/pull/101".to_owned(),
    }];
    let root = seed(
        home.path(),
        &s,
        "Fix the retry loop",
        "stopped: done, exit 0",
    );
    fs::write(
        root.join("checkpoint.md"),
        "+++\nprs = [101]\n+++\n\n## Done\n- it\n",
    )
    .unwrap();
    fs::write(
        root.join("status.json"),
        r#"{"scout_project":"sandbox-fix-retry-3f9a","tasks":[1,2]}"#,
    )
    .unwrap();
    let mut log = String::new();
    for i in 0..60 {
        writeln!(
            log,
            "{{\"time\":\"t{i}\",\"method\":\"CONNECT\",\"host\":\"h{i}.example.com\",\"port\":\"443\",\"status\":\"200\",\"result\":\"TCP_TUNNEL\",\"req_bytes\":1,\"reply_bytes\":2}}"
        )
        .unwrap();
    }
    log.push_str("not json\n");
    log.push_str("{\"time\":\"t60\",\"method\":\"CONNECT\",\"host\":\"evil.example.com\",\"port\":\"443\",\"status\":\"403\",\"result\":\"TCP_DENIED\"}\n");
    fs::write(root.join("logs/proxy-access.log"), log).unwrap();

    let d = detail(home.path(), "fix-retry-3f9a", now(), 50).unwrap();
    assert_eq!(d.run.status, "done");
    assert!(d.checkpoint.unwrap().contains("## Done"));
    assert!(!d.prs_planned);
    assert_eq!(
        d.prs,
        vec![Pr {
            name: "01-extract-client".to_owned(),
            title: "move the client".to_owned(),
            number: Some(101),
            url: Some("https://github.com/acme/widgets/pull/101".to_owned()),
        }]
    );
    assert_eq!(d.scout_project.as_deref(), Some("sandbox-fix-retry-3f9a"));
    assert_eq!(d.traffic.len(), 50);
    let last = d.traffic.last().unwrap();
    assert_eq!(last.host, "evil.example.com");
    assert!(!last.allowed);
    assert_eq!(last.sent, 0);
    assert_eq!(d.traffic[0].host, "h11.example.com");
}

#[test]
fn detail_falls_back_to_the_planned_stack() {
    let home = tempfile::tempdir().unwrap();
    let s = state("new-0001", Status::Running, None, "2026-12-10T11:00:00Z");
    seed(home.path(), &s, "New", "round 1 of 10 started");
    let d = detail(home.path(), "new-0001", now(), 50).unwrap();
    assert!(d.prs_planned);
    assert_eq!(d.prs.len(), 2);
    assert_eq!(d.prs[1].name, "02-backoff");
    assert_eq!(d.prs[1].title, "add backoff");
    assert_eq!(d.prs[1].url, None);
    assert!(d.checkpoint.is_none());
    assert_eq!(d.traffic, Vec::<Traffic>::new());
    assert_eq!(d.scout_project.as_deref(), Some("sandbox-new-0001"));
    assert_eq!(d.scout_task, None);
}

#[test]
fn detail_names_the_leads_task_from_state_before_any_status() {
    let home = tempfile::tempdir().unwrap();
    let mut s = state("new-0001", Status::Starting, None, "2026-12-10T11:00:00Z");
    s.scout_project = Some("alpha".into());
    s.scout_task = Some("03-add-api".into());
    seed(home.path(), &s, "New", "starting");
    let d = detail(home.path(), "new-0001", now(), 50).unwrap();
    assert_eq!(d.scout_project.as_deref(), Some("alpha"));
    assert_eq!(d.scout_task.as_deref(), Some("03-add-api"));
}

#[test]
fn unknown_or_odd_ids_have_no_detail() {
    let home = tempfile::tempdir().unwrap();
    assert!(detail(home.path(), "nope-0000", now(), 50).is_none());
    for bad in ["", "..", "../x", "a/b", ".hidden", "UP"] {
        assert!(!valid_id(bad), "{bad}");
        assert!(detail(home.path(), bad, now(), 50).is_none());
    }
    assert!(valid_id("fix-retry-3f9a"));
}

#[test]
fn no_runs_is_an_empty_list() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(runs(home.path(), now()), Vec::<Run>::new());
}
