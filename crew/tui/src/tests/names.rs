//! Names, labels, scout's list row, folder trust and the lifecycle CLI.

use std::ffi::OsString;
use std::path::Path;

use crate::cli::{parse, Command};
use crate::names::{current_task, lead_name, window_label, MAX_LABEL};

#[test]
fn labels_follow_the_task_and_cut_only_the_task() {
    assert_eq!(
        window_label("alpha", Some("03-add-retry")),
        "alpha · 03 add-retry"
    );
    assert_eq!(window_label("alpha", None), "alpha · idle");
    let long = window_label(
        "alpha",
        Some("12-a-very-long-task-slug-that-goes-on-and-on"),
    );
    assert_eq!(long.chars().count(), MAX_LABEL);
    assert!(
        long.starts_with("alpha · 12 a-very") && long.ends_with('…'),
        "{long}"
    );
    let project = "p".repeat(40);
    assert!(window_label(&project, Some("01-x")).starts_with(&project));
    assert_eq!(lead_name("alpha"), "lead-alpha");
}

#[test]
fn the_current_task_is_the_lowest_numbered_open_one() {
    assert_eq!(current_task(["10-b", "09-a", "100-c"]), Some("09-a"));
    assert_eq!(current_task([]), None);
}

#[test]
fn scout_rows_give_status_and_current_task() {
    let text = r#"[{"id":"alpha","status":"active","working":["05-e"],"waiting":["04-d"],
        "blocked":["06-f"]},{"id":"beta","status":"done","working":[]}]"#;
    let alpha = crate::system::project_from_list(text, "alpha")
        .unwrap()
        .unwrap();
    assert_eq!(alpha.current_task.as_deref(), Some("04-d"));
    let beta = crate::system::project_from_list(text, "beta")
        .unwrap()
        .unwrap();
    assert!(beta.is_closed() && beta.current_task.is_none());
    assert!(crate::system::project_from_list(text, "gamma")
        .unwrap()
        .is_none());
}

#[test]
fn trust_is_read_from_the_folder_or_one_above() {
    let json = r#"{"projects":{"/code/alpha":{"hasTrustDialogAccepted":true},
        "/code/beta":{"hasTrustDialogAccepted":false},"/work":{"hasTrustDialogAccepted":true}}}"#;
    let trusted = |d: &str| crate::system::trusted_in(json, Path::new(d), None);
    assert!(trusted("/code/alpha"));
    assert!(trusted("/work/deep/repo"));
    assert!(!trusted("/code/beta"));
    assert!(!trusted("/code"));
    assert!(!crate::system::trusted_in(
        "not json",
        Path::new("/code/alpha"),
        None
    ));
}

#[test]
fn trust_above_the_git_repo_does_not_count() {
    // Claude Code shows the dialog in a repo whose parent alone is trusted.
    let json = r#"{"projects":{"/work":{"hasTrustDialogAccepted":true},
        "/code/alpha":{"hasTrustDialogAccepted":true}}}"#;
    let in_repo =
        |d: &str, root: &str| crate::system::trusted_in(json, Path::new(d), Some(Path::new(root)));
    assert!(!in_repo("/work/repo", "/work/repo"));
    assert!(!in_repo("/work/repo/sub", "/work/repo"));
    assert!(in_repo("/code/alpha/sub", "/code/alpha"));
    assert!(in_repo("/code/alpha", "/code/alpha"));
}

#[test]
fn a_worktree_is_trusted_by_its_main_checkout() {
    // Claude Code keys a linked worktree's trust by its main repository.
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = std::fs::canonicalize(tmp.path()).expect("real");
    let main = root.join("main");
    let wt = root.join("wt");
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(args)
            .output()
            .expect("git")
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    let m = main.display().to_string();
    git(&["init", "-q", &m]);
    git(&[
        "-C",
        &m,
        "-c",
        "user.email=t@t",
        "-c",
        "user.name=t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "x",
    ]);
    git(&["-C", &m, "worktree", "add", "-q", &wt.display().to_string()]);
    assert_eq!(crate::system::main_worktree(&wt), Some(main.clone()));
    assert_eq!(
        crate::system::main_worktree(&main),
        None,
        "the main checkout itself"
    );
    let json = format!(r#"{{"projects":{{"{m}":{{"hasTrustDialogAccepted":true}}}}}}"#);
    assert!(crate::system::folder_trusted_in(&json, &wt));
    assert!(crate::system::folder_trusted_in(&json, &wt.join("sub")));
    assert!(crate::system::folder_trusted_in(&json, &main));
    assert!(
        !crate::system::trusted_in(&json, &wt, Some(&wt)),
        "no entry of its own"
    );
    let untrusted = format!(r#"{{"projects":{{"{m}":{{"hasTrustDialogAccepted":false}}}}}}"#);
    assert!(!crate::system::folder_trusted_in(&untrusted, &wt));
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

#[test]
fn lifecycle_commands_parse() {
    assert_eq!(
        parse(args(&["start", "alpha", "--dir", "/x", "--config=/c.toml"])),
        Ok(Command::Start {
            project: "alpha".to_owned(),
            dir: Some("/x".into()),
            config: Some("/c.toml".into()),
        })
    );
    assert_eq!(
        parse(args(&["lead", "alpha", "--fresh"])),
        Ok(Command::Lead {
            project: "alpha".to_owned(),
            fresh: true,
            config: None,
        })
    );
    assert_eq!(
        parse(args(&["stop", "--now", "alpha"])),
        Ok(Command::Stop {
            project: "alpha".to_owned(),
            now: true,
            config: None,
        })
    );
    assert_eq!(
        parse(args(&["ready", "alpha"])),
        Ok(Command::Ready {
            project: "alpha".to_owned()
        })
    );
    for bad in [
        &["start"][..],
        &["start", "a", "b"],
        &["lead", "a", "--dir", "/x"],
        &["stop", "a", "--fresh"],
        &["start", "a", "--dir"],
        &["ready", "a", "--config", "x"],
    ] {
        assert!(parse(args(bad)).is_err(), "{bad:?}");
    }
}
