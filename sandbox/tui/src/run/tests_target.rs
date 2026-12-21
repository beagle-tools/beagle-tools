//! `--scout-project P --scout-task T`: the flags, the checks against the
//! store, and a run against the fake podman that reports into the lead's
//! task: log lines and links only, cleaned, never a status, and no
//! `sandbox-<id>` project.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use super::fake::{run_at, write_out, Opts, Round, Run};
use super::folder::{self, Layout, RunToml};
use super::forward::{self, clean, Forwarder, MAX_LINE};
use super::resume::{self, Request};
use super::target::{for_resume, resolve, Target};
use super::{mirror, parse, Cmd};
use crate::budget::Limits;

const ID: &str = "fix-retry-1a2b";
const PLAN: &str = include_str!("../../../examples/plan.md");

fn doc(title: &str, status: &str) -> String {
    format!(
        "+++\ntitle = \"{title}\"\nstatus = \"{status}\"\ncreated = \"2026-12-10T10:00:00Z\"\n+++\n\n## Steps\n\nThe lead's text.\n"
    )
}

/// A store with project `alpha` (`project`) and its tasks.
fn store(dir: &Path, project: &str, tasks: &[(&str, &str)]) {
    let p = dir.join("alpha");
    fs::create_dir_all(p.join("tasks")).unwrap();
    fs::write(p.join("project.md"), doc("Alpha", project)).unwrap();
    for (name, status) in tasks {
        fs::write(
            p.join("tasks").join(format!("{name}.md")),
            doc(name, status),
        )
        .unwrap();
    }
}

fn status_of(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap();
    let (front, _) = super::mirror_check::split(&text).unwrap();
    let t: toml::Table = front.parse().unwrap();
    t["status"].as_str().unwrap().to_owned()
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn the_flags_go_together_on_run_and_resume() {
    let cmd = |w: &[&str]| parse(&args(w)).unwrap();
    let flags = ["--scout-project", "alpha", "--scout-task", "03"];
    let mut words = vec!["run", "p.md", "-d"];
    words.extend(flags);
    assert_eq!(
        cmd(&words),
        Ok(Cmd::Run {
            plan: "p.md".into(),
            detach: true,
            max_rounds: None,
            scout: Some(("alpha".into(), "03".into())),
        })
    );
    let mut words = vec!["resume", ID];
    words.extend(flags);
    assert!(matches!(
        cmd(&words),
        Ok(Cmd::Resume { scout: Some((p, t)), .. }) if p == "alpha" && t == "03"
    ));
    for bad in [
        &["run", "p.md", "--scout-project", "alpha"][..],
        &["resume", ID, "--scout-task", "03"],
        &[
            "run",
            "p.md",
            "--scout-project",
            "Alpha!",
            "--scout-task",
            "03",
        ],
        &[
            "run",
            "p.md",
            "--scout-project",
            "alpha",
            "--scout-task",
            "../x",
        ],
        &["run", "p.md", "--scout-project", "--scout-task", "03"],
    ] {
        assert!(cmd(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn resolve_refuses_missing_or_closed_projects_and_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let err = resolve(root, "alpha", "03").unwrap_err();
    assert!(err.contains("no open scout project `alpha`"), "{err}");
    for closed in ["done", "dropped"] {
        store(root, closed, &[("03-add-api", "todo")]);
        let err = resolve(root, "alpha", "03").unwrap_err();
        assert!(err.contains(&format!("is {closed}")), "{err}");
    }
    store(
        root,
        "active",
        &[
            ("01-read", "done"),
            ("02-skip", "skipped"),
            ("03-add-api", "working"),
        ],
    );
    let err = resolve(root, "alpha", "9").unwrap_err();
    assert!(err.contains("has no task `9`"), "{err}");
    for closed in ["01", "skip"] {
        let err = resolve(root, "alpha", closed).unwrap_err();
        assert!(err.contains("an open task"), "{err}");
    }
    let want = Target {
        project: "alpha".into(),
        task: "03-add-api".into(),
    };
    for r in ["3", "03", "add-api", "03-add-api"] {
        assert_eq!(resolve(root, "alpha", r), Ok(want.clone()), "{r}");
    }
}

#[test]
fn clean_strips_escapes_controls_and_bidi_and_caps() {
    let dirty = "\u{1b}[31mred\u{1b}[0m \u{1b}]0;title\u{7}ok\u{0}\r\nnext\u{202e}gnp.exe\u{200b}";
    assert_eq!(clean(dirty, 100), "red ok nextgnp.exe");
    let long = "x".repeat(MAX_LINE * 2);
    assert!(clean(&long, MAX_LINE).chars().count() <= MAX_LINE + 1);
}

/// A run folder whose `run.toml` reports into `alpha/03-add-api`.
fn lead_run(home: &Path) -> Layout {
    let layout = Layout::new(home, ID);
    let toml = RunToml {
        id: ID.into(),
        plan: "plan.md".into(),
        repo: "acme/widgets".into(),
        max_rounds: None,
        attempt: 1,
        image: "beagle-sandbox:test".into(),
        scout_project: Some("alpha".into()),
        scout_task: Some("03-add-api".into()),
        github_login: None,
        github_why: None,
    };
    folder::create(&layout, PLAN, &toml).unwrap();
    layout
}

/// The agent's round: its own task done, a hostile log, a PR, a stop.
fn agent_round() -> Round {
    Box::new(|l: &Layout| {
        let src = mirror::source(l, ID);
        fs::write(src.join("tasks/01-add-retry.md"), doc("Add retry", "done")).unwrap();
        let hostile = format!(
            "`01-add-retry` done \u{1b}[2J\u{1b}]52;c;cHduZWQ=\u{7}\u{202e} {}",
            "y".repeat(1000)
        );
        let log = format!(
            "{}\n{}\n",
            mirror::log_line("`01-add-retry` started"),
            mirror::log_line(&hostile)
        );
        fs::write(src.join("log.md"), log).unwrap();
        write_out(
            l,
            "stack.json",
            r#"{"sandbox":"fix-retry-1a2b","prs":[{"name":"01-add-retry","branch":"sandbox/fix-retry-1a2b/01-add-retry","number":7,"url":"https://github.com/acme/widgets/pull/7"}]}"#,
        );
        write_out(
            l,
            "stop.json",
            r#"{"reason":"agent_blocked","summary":"need a decision"}"#,
        );
        super::fake::OK_STREAM.to_owned()
    })
}

fn lead_mode_run() -> Run {
    let home = tempfile::tempdir().unwrap();
    store(
        &home.path().join("store"),
        "active",
        &[("03-add-api", "working")],
    );
    lead_run(home.path());
    run_at(
        home,
        vec![agent_round()],
        Limits::default(),
        |_| {},
        Opts::graceful(Vec::new()),
    )
}

#[test]
fn a_lead_mode_run_logs_into_the_task_and_changes_no_status() {
    let r = lead_mode_run();
    let store = r.home.path().join("store");
    assert!(
        !store.join(format!("sandbox-{ID}")).exists(),
        "no project of its own"
    );
    let alpha = store.join("alpha");
    let task = alpha.join("tasks/03-add-api.md");
    assert_eq!(status_of(&task), "working", "the lead owns the status");
    assert_eq!(status_of(&alpha.join("project.md")), "active");
    let task_text = fs::read_to_string(&task).unwrap();
    assert!(
        task_text.ends_with("## Steps\n\nThe lead's text.\n"),
        "{task_text}"
    );
    for link in [
        "beagle://sandbox/fix-retry-1a2b",
        "https://github.com/acme/widgets/pull/7",
    ] {
        assert!(task_text.contains(link), "{link} in\n{task_text}");
    }
    let names: Vec<_> = fs::read_dir(alpha.join("tasks"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(names.len(), 1, "no task added");

    let log = fs::read_to_string(alpha.join("log.md")).unwrap();
    for want in [
        "`03-add-api` sbx-fix-retry-1a2b: runner: attempt 1 starting",
        "`03-add-api` sbx-fix-retry-1a2b: `01-add-retry` started",
        "`03-add-api` sbx-fix-retry-1a2b: steps 1/1 done",
        "`03-add-api` sbx-fix-retry-1a2b: linked https://github.com/acme/widgets/pull/7",
        "sbx-fix-retry-1a2b: runner: stopped: agent_blocked",
    ] {
        assert!(log.contains(want), "{want:?} in\n{log}");
    }
    assert_eq!(log.matches("attempt 1 starting").count(), 1, "{log}");
    for line in log.lines() {
        assert!(line.starts_with("- **"), "{line:?}");
        assert!(
            line.contains("`03-add-api` sbx-fix-retry-1a2b: "),
            "{line:?}"
        );
        assert!(
            !line.chars().any(|c| c.is_control() || c == '\u{202e}'),
            "{line:?}"
        );
        assert!(line.chars().count() < MAX_LINE + 80, "{line:?}");
    }
    assert!(!log.contains("cHduZWQ"), "the OSC 52 payload is dropped");

    let status: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.layout.root.join("status.json")).unwrap())
            .unwrap();
    assert_eq!(status["scout_project"], "alpha");
    assert_eq!(status["scout_task"], "03-add-api");
    assert!(status["mirror_error"].is_null(), "{status}");
    let st = folder::read_state(&r.layout).unwrap();
    assert_eq!(st.scout_project.as_deref(), Some("alpha"));
    assert_eq!(st.scout_task.as_deref(), Some("03-add-api"));

    // Another sync, as a resumed runner makes: nothing is repeated.
    let before = fs::read_to_string(alpha.join("log.md")).unwrap();
    let t = Target::of(&st).unwrap();
    forward::sync(&store, &r.layout, &st, &t, &mut Forwarder::default()).unwrap();
    assert_eq!(fs::read_to_string(alpha.join("log.md")).unwrap(), before);
}

#[test]
fn a_gone_task_is_a_mirror_error_not_a_new_file() {
    let r = lead_mode_run();
    let store = r.home.path().join("store");
    let task = store.join("alpha/tasks/03-add-api.md");
    fs::remove_file(&task).unwrap();
    let st = folder::read_state(&r.layout).unwrap();
    let t = Target::of(&st).unwrap();
    let err = forward::sync(&store, &r.layout, &st, &t, &mut Forwarder::default()).unwrap_err();
    assert!(err.contains("is gone"), "{err}");
    assert!(!task.exists());
}

#[test]
fn resume_inherits_the_target_or_takes_the_flags_and_rechecks_it() {
    let r = lead_mode_run();
    let store = r.home.path().join("store");
    let run = folder::read_run_toml(&r.layout).unwrap();
    let root = || Ok(store.clone());
    let alpha03 = Target {
        project: "alpha".into(),
        task: "03-add-api".into(),
    };
    assert_eq!(for_resume(&run, None, root), Ok(Some(alpha03.clone())));
    let mut own = run.clone();
    own.scout_project = None;
    own.scout_task = None;
    assert_eq!(for_resume(&own, None, || panic!("not asked")), Ok(None));
    store_task(&store, "04-docs", "todo");
    let flags = Some(("alpha".to_owned(), "4".to_owned()));
    assert_eq!(
        for_resume(&run, flags, root).unwrap().unwrap().task,
        "04-docs"
    );
    store_task(&store, "03-add-api", "done");
    let err = for_resume(&run, None, root).unwrap_err();
    assert!(err.contains("is done"), "{err}");
    store_task(&store, "03-add-api", "working");

    // `prepare` with no override keeps run.toml's target in state.json.
    resume::prepare(&r.layout, ID, Request::default(), &|_| false).unwrap();
    let st = folder::read_state(&r.layout).unwrap();
    assert_eq!(st.scout_task.as_deref(), Some("03-add-api"));
}

fn store_task(store: &Path, name: &str, status: &str) {
    fs::write(
        store.join("alpha/tasks").join(format!("{name}.md")),
        doc(name, status),
    )
    .unwrap();
}
