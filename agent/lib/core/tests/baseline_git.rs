//! The `examples/baseline` git upkeep scripts: worktree-vacuum removes only
//! worktrees that are safe to lose, and branch-sweep lists old branches
//! without touching them. Real git repos, a fake `gh`.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use common::{git, Rig};

/// A fake `gh` answering `pr list --head <branch>` from
/// `<rig>/prs/<branch>`: the line the script's `--jq` would print, or
/// nothing for "no PR". A missing file is a failed lookup.
fn gh_rig() -> Rig {
    let mut rig = Rig::new();
    let prs = rig.path().join("prs");
    std::fs::create_dir_all(&prs).unwrap();
    rig.fake(
        "gh",
        &format!(
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = --head ] && b=$2; shift; done\n\
             f='{}'/\"$b\"\n[ -f \"$f\" ] || exit 1\ncat \"$f\"\n",
            prs.display()
        ),
    );
    rig.set(
        "BASELINE_REPOS",
        rig.path().join("code").display().to_string(),
    );
    rig
}

fn pr(rig: &Rig, branch: &str, line: &str) {
    std::fs::write(rig.path().join("prs").join(branch), line).unwrap();
}

/// `code/acme/widgets` with one commit on main.
fn repo(rig: &Rig) -> PathBuf {
    let repo = rig.path().join("code/acme/widgets");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "me@example.com"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    repo
}

/// A worktree on `branch` with one commit; returns its path and commit.
fn worktree(repo: &Path, branch: &str) -> (PathBuf, String) {
    let wt = repo.parent().unwrap().join(format!("wt-{branch}"));
    git(
        repo,
        &["worktree", "add", "-q", "-b", branch, wt.to_str().unwrap()],
    );
    git(&wt, &["commit", "-q", "--allow-empty", "-m", branch]);
    let head = git(&wt, &["rev-parse", "HEAD"]);
    (wt, head)
}

const LONG_AGO: &str = "2020-01-01T00:00:00Z";

#[test]
fn vacuum_removes_only_worktrees_that_are_safe_to_lose() {
    let mut rig = gh_rig();
    let repo = repo(&rig);

    let (done, done_head) = worktree(&repo, "done");
    pr(
        &rig,
        "done",
        &format!("1\tMERGED\t{done_head}\t{LONG_AGO}\n"),
    );

    let (open, open_head) = worktree(&repo, "open");
    pr(&rig, "open", &format!("2\tOPEN\t{open_head}\t\n"));

    let (extra, extra_head) = worktree(&repo, "extra");
    pr(
        &rig,
        "extra",
        &format!("3\tCLOSED\t{extra_head}\t{LONG_AGO}\n"),
    );
    git(
        &extra,
        &["commit", "-q", "--allow-empty", "-m", "after the PR"],
    );

    let (dirty, dirty_head) = worktree(&repo, "dirty");
    pr(
        &rig,
        "dirty",
        &format!("4\tMERGED\t{dirty_head}\t{LONG_AGO}\n"),
    );
    std::fs::write(dirty.join("notes.txt"), "wip").unwrap();

    let (fresh, fresh_head) = worktree(&repo, "fresh");
    pr(
        &rig,
        "fresh",
        &format!("5\tMERGED\t{fresh_head}\t2999-01-01T00:00:00Z\n"),
    );

    let (nopr, _) = worktree(&repo, "nopr");
    pr(&rig, "nopr", "");

    let (unknown, _) = worktree(&repo, "unknown"); // gh fails for it

    let out = rig.run("worktree-vacuum.sh", "worktree-vacuum");
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert!(!done.exists(), "{}", out.stdout);
    assert_eq!(git(&repo, &["branch", "--list", "done"]), "");
    for kept in [&open, &extra, &dirty, &fresh, &nopr, &unknown] {
        assert!(
            kept.exists(),
            "{} was removed:\n{}",
            kept.display(),
            out.stdout
        );
    }
    assert!(
        out.stdout.contains("done (1 removed, 6 kept)"),
        "{}",
        out.stdout
    );
    assert_eq!(
        out.notify.as_deref(),
        Some("removed 1 worktree(s) whose PR is done\n")
    );
}

#[test]
fn vacuum_dry_run_removes_nothing() {
    let mut rig = gh_rig();
    let repo = repo(&rig);
    let (done, head) = worktree(&repo, "done");
    pr(&rig, "done", &format!("1\tMERGED\t{head}\t{LONG_AGO}\n"));
    rig.set("AGENTD_PARAM_DRY_RUN", "true");

    let out = rig.run("worktree-vacuum.sh", "worktree-vacuum");
    assert!(out.ok, "{}", out.stderr);
    assert!(done.exists());
    assert!(out.stdout.contains("would remove"), "{}", out.stdout);
    assert_eq!(out.notify, None);
}

/// `repo` cloned from a bare origin holding `branches`, each one commit by
/// `email` dated `date`.
fn with_origin(rig: &Rig, branches: &[(&str, &str, &str)]) -> PathBuf {
    let origin = rig.path().join("origin.git");
    git(
        rig.path(),
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    let repo = repo(rig);
    git(
        &repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&repo, &["push", "-q", "origin", "main"]);
    for (branch, email, date) in branches {
        git(&repo, &["checkout", "-q", "-b", branch, "main"]);
        let out = std::process::Command::new("git")
            .args(["commit", "-q", "--allow-empty", "-m", branch])
            .current_dir(&repo)
            .env("GIT_AUTHOR_NAME", "Someone")
            .env("GIT_AUTHOR_EMAIL", email)
            .env("GIT_COMMITTER_NAME", "Someone")
            .env("GIT_COMMITTER_EMAIL", email)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .envs(
                [("GIT_AUTHOR_DATE", *date), ("GIT_COMMITTER_DATE", *date)]
                    .into_iter()
                    .filter(|(_, d)| !d.is_empty()),
            )
            .output()
            .unwrap();
        assert!(out.status.success());
        git(&repo, &["push", "-q", "origin", branch]);
    }
    git(&repo, &["checkout", "-q", "main"]);
    repo
}

#[test]
fn sweep_lists_old_branches_of_mine_with_no_open_pr() {
    let mut rig = gh_rig();
    let old = "2020-01-01T00:00:00Z";
    let repo = with_origin(
        &rig,
        &[
            ("stale", "me@example.com", old),
            ("has-pr", "me@example.com", old),
            ("theirs", "them@example.com", old),
            ("recent", "me@example.com", ""),
        ],
    );
    pr(&rig, "stale", "0\n");
    pr(&rig, "has-pr", "1\n");

    let out = rig.run("branch-sweep.sh", "branch-sweep");
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    let report = std::fs::read_to_string(out.data.join("branches.md")).unwrap();
    assert!(report.contains("`stale`"), "{report}");
    for skipped in ["has-pr", "theirs", "recent", "main"] {
        assert!(
            !report.contains(&format!("`{skipped}`")),
            "{skipped} listed:\n{report}"
        );
    }
    assert_eq!(
        out.notify.as_deref(),
        Some("1 old branch(es) with no open PR — see branches.md\n")
    );
    // Report only: the branch is still on origin.
    assert!(git(&repo, &["ls-remote", "--heads", "origin", "stale"]).contains("stale"));
}

#[test]
fn sweep_with_nothing_to_report_stays_quiet() {
    let mut rig = gh_rig();
    with_origin(&rig, &[]);
    let out = rig.run("branch-sweep.sh", "branch-sweep");
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(out.notify, None);
    assert!(!out.data.join("branches.md").exists());
}
