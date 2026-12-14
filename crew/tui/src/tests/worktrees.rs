//! Cleaning a retired lead's clone: worktrees with nothing to lose go,
//! dirty, unpushed and foreign ones stay and are reported, and the clone
//! goes only when its project is done and nothing is left in it. Every
//! repo is a local bare one in a temp folder.

use std::path::{Path, PathBuf};

use super::lead::H;
use super::workdir::{gamma, git};
use crate::lead::SweepOptions;
use crate::worktrees::parse_list;

const WAIT: SweepOptions = SweepOptions {
    dry_run: false,
    wait: true,
};

/// Adds a worktree at `path` on a new branch `branch` of `clone`, with one
/// commit of its own when `commit`.
fn worktree(clone: &Path, path: &Path, branch: &str, commit: bool) -> PathBuf {
    git(
        clone,
        &[
            "worktree",
            "add",
            "-q",
            path.to_str().unwrap(),
            "-b",
            branch,
        ],
    );
    if commit {
        let file = format!("{}.txt", branch.replace('/', "-"));
        std::fs::write(path.join(&file), branch).unwrap();
        git(path, &["add", "."]);
        git(path, &["commit", "-q", "-m", branch]);
    }
    path.to_path_buf()
}

fn task(clone: &Path, name: &str, commit: bool) -> PathBuf {
    let path = clone.join(".claude/worktrees").join(name);
    worktree(clone, &path, &format!("gamma/{name}"), commit)
}

fn actions(h: &H) -> Vec<(String, String)> {
    crate::audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action.starts_with("worktree.") || l.action.starts_with("clone."))
        .map(|l| {
            let path = l.detail["path"].as_str().unwrap_or("").to_owned();
            (l.action, path)
        })
        .collect()
}

#[test]
fn porcelain_list_parses() {
    let text = "worktree /r\nHEAD abc\nbranch refs/heads/main\n\nworktree /r/.claude/worktrees/01\nHEAD def\nbranch refs/heads/p/01\nlocked\n\nworktree /gone\nHEAD 123\ndetached\nprunable gitdir file points to non-existent location\n";
    let l = parse_list(text);
    assert_eq!(l.len(), 3);
    assert_eq!(l[1].branch.as_deref(), Some("p/01"));
    assert!(l[1].locked && !l[1].prunable);
    assert_eq!(l[2].branch, None);
    assert!(l[2].prunable);
}

#[test]
fn retire_removes_safe_worktrees_and_keeps_the_rest() {
    let (h, clone) = gamma(None);
    h.start("gamma").unwrap();
    let merged = task(&clone, "01-merged", true);
    git(&merged, &["push", "-q", "origin", "HEAD:main"]);
    let pushed = task(&clone, "02-pushed", true);
    git(&pushed, &["push", "-q", "origin", "gamma/02-pushed"]);
    let clean = task(&clone, "03-clean", false);
    let dirty = task(&clone, "04-dirty", false);
    std::fs::write(dirty.join("notes.txt"), "draft").unwrap();
    let unpushed = task(&clone, "05-unpushed", true);
    let foreign = worktree(&clone, &h.fx.path("elsewhere"), "gamma/foreign", false);

    h.close("gamma", "done");
    let found = h.sweep(WAIT);
    let gamma: Vec<_> = found.iter().filter(|f| f.subject == "gamma").collect();
    assert_eq!(gamma.len(), 1, "{found:?}");
    assert_eq!(gamma[0].kind, "retired");
    let d = &gamma[0].detail;
    for gone in [&merged, &pushed, &clean] {
        assert!(!gone.exists(), "{} should be removed: {d}", gone.display());
        let name = gone.file_name().unwrap().to_string_lossy();
        assert!(d.contains(&format!("{name} (gamma/{name}): clean")), "{d}");
    }
    for kept in [&dirty, &unpushed, &foreign] {
        assert!(kept.exists(), "{} should be kept: {d}", kept.display());
    }
    assert!(
        d.contains("04-dirty (gamma/04-dirty): it has uncommitted or untracked changes (1 file)"),
        "{d}"
    );
    assert!(
        d.contains("05-unpushed (gamma/05-unpushed): it has 1 commit not on origin"),
        "{d}"
    );
    assert!(
        d.contains("crew never touches a copy it didn't make"),
        "{d}"
    );
    assert!(
        d.contains("kept its clone") && d.contains("it still has 3 worktree(s)"),
        "{d}"
    );
    assert!(clone.exists());
    let a = actions(&h);
    let count = |act: &str| a.iter().filter(|(x, _)| x == act).count();
    assert_eq!(count("worktree.removed"), 3, "{a:?}");
    assert_eq!(count("worktree.kept"), 3, "{a:?}");
    assert_eq!(count("clone.kept"), 1, "{a:?}");
    assert_eq!(count("clone.removed"), 0, "{a:?}");

    // The user deals with the leftovers; the next sweep finishes the job.
    std::fs::remove_file(dirty.join("notes.txt")).unwrap();
    git(&unpushed, &["push", "-q", "origin", "gamma/05-unpushed"]);
    git(&clone, &["worktree", "remove", foreign.to_str().unwrap()]);
    let found = h.sweep(WAIT);
    let gamma: Vec<_> = found.iter().filter(|f| f.subject == "gamma").collect();
    assert_eq!(gamma.len(), 1, "{found:?}");
    assert_eq!(gamma[0].kind, "cleaned", "{found:?}");
    assert!(gamma[0].detail.contains("removed its clone"), "{found:?}");
    assert!(!clone.exists());
    assert_eq!(
        actions(&h)
            .iter()
            .filter(|(x, _)| x == "clone.removed")
            .count(),
        1
    );
    // Nothing left: later sweeps say nothing about gamma.
    assert!(h.sweep(WAIT).iter().all(|f| f.subject != "gamma"));
}

#[test]
fn a_squash_merged_branch_counts_as_merged() {
    let (h, clone) = gamma(None);
    h.start("gamma").unwrap();
    let wt = task(&clone, "01-squashed", true);
    // The PR was squash-merged: the same change lands on main as a new
    // commit, and the branch itself was never pushed.
    let other = h.fx.path("other");
    let origin = {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&clone)
            .args(["remote", "get-url", "origin"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(
        h.fx.dir.path(),
        &["clone", "-q", &origin, other.to_str().unwrap()],
    );
    std::fs::write(other.join("gamma-01-squashed.txt"), "gamma/01-squashed").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "squash"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    h.close("gamma", "done");
    let found = h.sweep(WAIT);
    assert!(!wt.exists(), "{found:?}");
    // The local branch is merged too, so the clone goes.
    assert!(!clone.exists(), "{found:?}");
}

#[test]
fn a_dropped_project_keeps_its_clean_clone() {
    let (h, clone) = gamma(None);
    h.start("gamma").unwrap();
    let wt = task(&clone, "01-clean", false);
    h.close("gamma", "dropped");
    let found = h.sweep(WAIT);
    let d = &found.iter().find(|f| f.subject == "gamma").unwrap().detail;
    assert!(!wt.exists(), "{d}");
    assert!(clone.exists(), "{d}");
    assert!(d.contains("the project was dropped"), "{d}");
    // A dropped clone with nothing else in it is not reported again.
    assert!(h.sweep(WAIT).iter().all(|f| f.subject != "gamma"));
}

#[test]
fn a_dir_project_folder_is_never_touched() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let dir = h.record("alpha").dir;
    h.close("alpha", "done");
    let found = h.sweep(WAIT);
    let d = &found.iter().find(|f| f.subject == "alpha").unwrap().detail;
    assert!(!d.contains("worktree") && !d.contains("clone"), "{d}");
    assert!(dir.exists());
    assert_eq!(actions(&h), Vec::<(String, String)>::new());
}

#[test]
fn a_dry_sweep_changes_nothing() {
    let (h, clone) = gamma(None);
    h.start("gamma").unwrap();
    let dirty = task(&clone, "01-dirty", false);
    std::fs::write(dirty.join("x"), "x").unwrap();
    h.close("gamma", "done");
    h.sweep(WAIT);
    std::fs::remove_file(dirty.join("x")).unwrap();
    let found = h.sweep(SweepOptions {
        dry_run: true,
        wait: false,
    });
    let f = found.iter().find(|f| f.subject == "gamma").unwrap();
    assert_eq!(f.kind, "would", "{found:?}");
    assert!(f.detail.contains("would remove worktree"), "{found:?}");
    assert!(dirty.exists() && clone.exists());
}
