//! The scout mirror and `status.json`: what the agent wrote is checked
//! before it is copied, the copy is marked and kept in step, and a run
//! against the fake podman leaves both behind.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::path::{Path, PathBuf};

use super::fake::{assert_stopped, run, write_out, Round, OK_STREAM};
use super::folder::Layout;
use super::mirror::{self, merged_log, parse_root, sync, LINK};
use super::mirror_check::{snapshot, task_name, MAX_FILE};
use crate::budget::Limits;
use crate::stop::StopReason;

const ID: &str = "fix-retry-1a2b";
const PROJECT: &str = "+++\ntitle = \"Sandbox: fix retry\"\nstatus = \"active\"\n\
                       created = \"2026-12-10T10:00:00Z\"\n+++\n\n## Goal\n\nRetry.\n";

fn task(title: &str, status: &str) -> String {
    format!(
        "+++\ntitle = \"{title}\"\nstatus = \"{status}\"\ncreated = \"2026-12-10T10:01:00Z\"\n+++\n\n## Steps\n"
    )
}

/// A run folder under a temp dir, with the agent's project folder.
fn folder() -> (tempfile::TempDir, Layout, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let layout = Layout::new(home.path(), ID);
    let src = mirror::source(&layout, ID);
    fs::create_dir_all(src.join("tasks")).unwrap();
    fs::create_dir_all(layout.logs()).unwrap();
    (home, layout, src)
}

fn put(dir: &Path, name: &str, text: &str) {
    fs::write(dir.join(name), text).unwrap();
}

#[test]
fn only_scout_files_with_scouts_schema_pass() {
    let (home, _layout, src) = folder();
    put(&src, "project.md", PROJECT);
    put(&src, "log.md", "- **2026-12-10 10:02 UTC** started\n");
    put(&src, "notes.txt", "hello");
    let tasks = src.join("tasks");
    put(&tasks, "01-read-code.md", &task("Read the code", "done"));
    put(&tasks, "02-add-retry.md", &task("Add retry", "working"));
    put(
        &tasks,
        "03-extra.md",
        &(task("Extra", "todo").replace("+++\n\n", "owner = \"me\"\n+++\n\n")),
    );
    put(&tasks, "04-bad-status.md", &task("Bad", "finished"));
    put(
        &tasks,
        "05-no-time.md",
        "+++\ntitle = \"x\"\nstatus = \"todo\"\ncreated = 5\n+++\n",
    );
    put(&tasks, "Bad_Name.md", &task("Bad name", "todo"));
    put(
        &tasks,
        "06-big.md",
        &"x".repeat(usize::try_from(MAX_FILE).unwrap() + 1),
    );
    let outside = home.path().join("secret.md");
    put(home.path(), "secret.md", &task("Secret", "todo"));
    std::os::unix::fs::symlink(&outside, tasks.join("07-link.md")).unwrap();
    fs::create_dir(tasks.join("08-dir.md")).unwrap();

    let s = snapshot(&src);
    assert!(s.project.is_some());
    assert!(s.log.is_some());
    let names: Vec<&str> = s.tasks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["01-read-code.md", "02-add-retry.md"]);
    let skipped = s.skipped.join("\n");
    for why in [
        "notes.txt: not a scout file",
        "03-extra.md: unknown key `owner`",
        "04-bad-status.md: status `finished`",
        "05-no-time.md: `created` is not a quoted RFC 3339 time",
        "Bad_Name.md: not named NN-slug.md",
        "06-big.md: ",
        "07-link.md: a symlink",
        "08-dir.md: not a regular file",
    ] {
        assert!(skipped.contains(why), "{why:?} in {skipped}");
    }
}

#[test]
fn a_symlinked_project_or_tasks_folder_is_not_followed() {
    let (home, _layout, src) = folder();
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    put(&elsewhere, "project.md", PROJECT);
    std::os::unix::fs::symlink(elsewhere.join("project.md"), src.join("project.md")).unwrap();
    fs::remove_dir(src.join("tasks")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, src.join("tasks")).unwrap();
    let s = snapshot(&src);
    assert!(s.project.is_none());
    assert_eq!(s.tasks.len(), 0);
    assert!(s.skipped.iter().any(|l| l == "tasks: not a folder"));
}

#[test]
fn task_names_follow_scout() {
    for ok in ["01-a.md", "12-add-retry.md", "3-x2.md"] {
        assert!(task_name(ok).is_ok(), "{ok}");
    }
    for bad in [
        "a.md",
        "01-.md",
        "01-A.md",
        "-x.md",
        "01-x.txt",
        "../01-x.md",
        "01-x/.md",
        "12345-x.md",
    ] {
        assert!(task_name(bad).is_err(), "{bad}");
    }
}

#[test]
fn sync_copies_marks_and_keeps_the_mirror_in_step() {
    let (home, layout, src) = folder();
    let store = home.path().join("store");
    put(&src, "project.md", PROJECT);
    put(
        &src.join("tasks"),
        "01-read-code.md",
        &task("Read the code", "done"),
    );
    put(
        &src.join("tasks"),
        "02-add-retry.md",
        &task("Add retry", "working"),
    );
    let s = sync(&store, &layout, ID).unwrap();
    assert_eq!(s.tasks, (1, 2));
    let (id, title, status) = s.current.unwrap();
    assert_eq!(
        (id.as_str(), title.as_str(), status.as_str()),
        ("02-add-retry", "Add retry", "working")
    );

    let dest = store.join("sandbox-fix-retry-1a2b");
    let project = fs::read_to_string(dest.join("project.md")).unwrap();
    assert!(
        project.contains(&format!("links = [\"{LINK}{ID}\"]")),
        "{project}"
    );
    assert!(project.contains("## Goal"));
    assert!(dest.join("tasks/01-read-code.md").exists());

    // A task the agent removed goes; one it changed follows.
    fs::remove_file(src.join("tasks/01-read-code.md")).unwrap();
    put(
        &src.join("tasks"),
        "02-add-retry.md",
        &task("Add retry", "done"),
    );
    let s = sync(&store, &layout, ID).unwrap();
    assert_eq!(s.tasks, (1, 1));
    assert!(s.current.is_none());
    assert!(!dest.join("tasks/01-read-code.md").exists());
    let t = fs::read_to_string(dest.join("tasks/02-add-retry.md")).unwrap();
    assert!(t.contains("status = \"done\""));
}

#[test]
fn sync_leaves_a_project_that_is_not_its_mirror_alone() {
    let (home, layout, src) = folder();
    let store = home.path().join("store");
    put(&src, "project.md", PROJECT);
    let mine = store.join("sandbox-fix-retry-1a2b");
    fs::create_dir_all(&mine).unwrap();
    put(&mine, "project.md", PROJECT);
    let err = sync(&store, &layout, ID).unwrap_err();
    assert!(err.contains("not this sandbox's mirror"), "{err}");
    assert_eq!(
        fs::read_to_string(mine.join("project.md")).unwrap(),
        PROJECT
    );
}

#[test]
fn sync_needs_a_valid_project() {
    let (home, layout, src) = folder();
    put(&src, "project.md", "no frontmatter");
    let err = sync(&home.path().join("store"), &layout, ID).unwrap_err();
    assert!(err.contains("no valid project.md"), "{err}");
}

#[test]
fn the_log_merges_the_agent_the_runner_and_net_changes_by_time() {
    let (_home, layout, _src) = folder();
    fs::write(
        layout.root.join(mirror::EVENTS),
        "- **2026-12-10 10:00 UTC** runner: attempt 1 starting\n\
         - **2026-12-10 10:30 UTC** runner: stopping: done (ok)\n",
    )
    .unwrap();
    fs::write(
        layout.root.join(crate::net::rules::CHANGE_LOG),
        "{\"time\":\"2026-12-10T10:10:00Z\",\"action\":\"block\",\"host\":\"evil.example.com\",\"applied\":true}\n\
         {\"time\":\"2026-12-10T10:20:00Z\",\"action\":\"allow\",\"host\":\"api.example.com\",\"applied\":false}\n\
         not json\n",
    )
    .unwrap();
    let agent = "- **2026-12-10 10:05 UTC** `01-read` read the code\n  wrapped line\n\
                 - **2026-12-10 10:15 UTC** wrote the retry\n";
    let log = merged_log(agent, &layout.root);
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(
        lines,
        [
            "- **2026-12-10 10:00 UTC** runner: attempt 1 starting",
            "- **2026-12-10 10:05 UTC** `01-read` read the code wrapped line",
            "- **2026-12-10 10:10 UTC** net: block `evil.example.com`",
            "- **2026-12-10 10:15 UTC** wrote the retry",
            "- **2026-12-10 10:20 UTC** net: allow `api.example.com` (the proxy reload failed)",
            "- **2026-12-10 10:30 UTC** runner: stopping: done (ok)",
        ]
    );
}

#[test]
fn scout_root_output_parses() {
    assert_eq!(
        parse_root("/tmp/store\t(--root)\n"),
        Some(PathBuf::from("/tmp/store"))
    );
    assert_eq!(parse_root("relative\t(x)"), None);
    assert_eq!(parse_root(""), None);
}

#[test]
fn a_run_mirrors_the_agents_project_and_writes_status() {
    let rounds: Vec<Round> = vec![Box::new(|l: &Layout| {
        let src = mirror::source(l, "fix-retry-1a2b");
        let seeded = fs::read_to_string(src.join("project.md")).unwrap();
        assert!(
            seeded.contains("status = \"active\""),
            "the runner seeds it"
        );
        fs::write(
            src.join("tasks/01-add-retry.md"),
            task("Add retry", "working"),
        )
        .unwrap();
        fs::write(
            src.join("log.md"),
            format!("{}\n", mirror::log_line("`01-add-retry` started")),
        )
        .unwrap();
        write_out(
            l,
            "progress.jsonl",
            "{\"round\":1,\"summary\":\"retry added\"}\n",
        );
        write_out(
            l,
            "stop.json",
            r#"{"reason":"agent_blocked","summary":"need a decision"}"#,
        );
        OK_STREAM.to_owned()
    })];
    let r = run(rounds, Limits::default());
    assert_stopped(&r, StopReason::AgentBlocked);
    let dest = r.home.path().join("store/sandbox-fix-retry-1a2b");
    let project = fs::read_to_string(dest.join("project.md")).unwrap();
    assert!(
        project.contains("beagle://sandbox/fix-retry-1a2b"),
        "{project}"
    );
    assert!(project.contains("Toy plan"));
    assert!(dest.join("tasks/01-add-retry.md").exists());
    let log = fs::read_to_string(dest.join("log.md")).unwrap();
    for line in [
        "runner: attempt 1 starting",
        "runner: round 1 of",
        "`01-add-retry` started",
        "runner: stopping: agent_blocked (need a decision)",
        "runner: stopped: agent_blocked, exit 15",
    ] {
        assert!(log.contains(line), "{line:?} in\n{log}");
    }
    let status: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.layout.root.join("status.json")).unwrap())
            .unwrap();
    assert_eq!(status["status"], "stopped");
    assert_eq!(status["stop_reason"], "agent_blocked");
    assert_eq!(status["round"], 1);
    assert_eq!(status["task"]["id"], "01-add-retry");
    assert_eq!(status["tasks"], serde_json::json!([0, 1]));
    assert_eq!(status["progress"], "retry added");
    assert_eq!(status["scout_project"], "sandbox-fix-retry-1a2b");
    assert!(
        status["scout_task"].is_null(),
        "no lead's task without the flags"
    );
    assert!(status["mirror_error"].is_null());
    assert!(status["heartbeat"].as_str().unwrap().ends_with('Z'));
}

#[test]
fn the_prompts_task_format_passes_the_mirrors_check() {
    let p = super::prompt::build(&super::prompt::Inputs {
        id: ID,
        round: 1,
        max_rounds: 5,
        usd_left: 1.0,
        time_left: std::time::Duration::from_mins(10),
        plan: "# Plan",
        checkpoint: None,
        note: None,
    });
    assert!(p.contains("/sandbox/scout/sandbox-fix-retry-1a2b/"));
    let (_, rest) = p.split_once("```toml\n").unwrap();
    let (toml, _) = rest.split_once("```").unwrap();
    let front: String = toml.lines().map(|l| l.trim().to_owned() + "\n").collect();
    let (_home, _layout, src) = folder();
    put(&src, "project.md", PROJECT);
    put(
        &src.join("tasks"),
        "01-add-retry.md",
        &format!("+++\n{front}+++\n\n## Steps\n"),
    );
    let s = snapshot(&src);
    assert_eq!(s.tasks.len(), 1, "{:?}", s.skipped);
    assert_eq!(s.tasks[0].status, "todo");
}
