//! Working copies: `work_root` and `[projects.X] repo` in crew.toml, the
//! clone `beagle crew start` makes, and the folders it refuses. Every repo
//! is a local bare one in a temp folder.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::lead::H;
use super::{problems, Fixture};
use crate::config::{check_with_state, load, parse};
use crate::lead::Actor;
use crate::ports::ScoutProject;
use crate::workdir::{clone_url, ensure_clone, is_clone_of, same_repo, Ensured, WORKTREES};

/// `git` for the test's own setup, away from the user's config.
pub(super) fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// A bare repo `<root>/<name>.git` with one commit; its `file://` URL.
pub(super) fn bare(root: &Path, name: &str) -> String {
    let src = root.join(format!("{name}-src"));
    std::fs::create_dir_all(&src).unwrap();
    git(&src, &["init", "-q"]);
    std::fs::write(src.join("README.md"), name).unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "init"]);
    let dest = root.join(format!("{name}.git"));
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            src.to_str().unwrap(),
            dest.to_str().unwrap(),
        ],
    );
    format!("file://{}", dest.display())
}

fn leftovers(parent: &Path) -> Vec<String> {
    std::fs::read_dir(parent)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.contains(".cloning-"))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn repo_spellings() {
    assert_eq!(
        clone_url("acme/widgets").as_deref(),
        Some("https://github.com/acme/widgets.git")
    );
    assert_eq!(
        clone_url("acme/widgets.git").as_deref(),
        Some("https://github.com/acme/widgets.git")
    );
    for url in [
        "https://example.com/a/b.git",
        "ssh://git@example.com/a/b",
        "git@github.com:acme/widgets.git",
        "file:///tmp/x.git",
    ] {
        assert_eq!(clone_url(url).as_deref(), Some(url), "{url}");
    }
    for bad in ["", "widgets", "-x/y", "a/b/c", "a b/c", "ftp://x/y", "../x"] {
        assert_eq!(clone_url(bad), None, "{bad}");
    }
    for same in [
        "https://github.com/Acme/widgets.git",
        "https://github.com/acme/widgets/",
        "git@github.com:acme/widgets.git",
        "ssh://git@github.com/acme/widgets",
    ] {
        assert!(same_repo("acme/widgets", same), "{same}");
    }
    assert!(!same_repo("acme/widgets", "acme/gadgets"));
    assert!(!same_repo(
        "acme/widgets",
        "https://gitlab.com/acme/widgets"
    ));
}

#[test]
fn a_missing_folder_is_cloned_once_with_worktrees_excluded() {
    let tmp = tempfile::tempdir().unwrap();
    let url = bare(tmp.path(), "alpha");
    let dest = tmp.path().join("work").join("alpha");
    assert_eq!(
        ensure_clone(&url, &dest).unwrap(),
        Ensured::Cloned(url.clone())
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("README.md")).unwrap(),
        "alpha"
    );
    let exclude = std::fs::read_to_string(dest.join(".git/info/exclude")).unwrap();
    assert!(exclude.lines().any(|l| l == WORKTREES), "{exclude}");
    assert!(is_clone_of(&dest, &url).is_ok());
    // Again: kept as it is, nothing appended.
    std::fs::write(dest.join("work.txt"), "mine").unwrap();
    assert_eq!(ensure_clone(&url, &dest).unwrap(), Ensured::Existing);
    assert_eq!(
        std::fs::read_to_string(dest.join("work.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(dest.join(".git/info/exclude")).unwrap(),
        exclude
    );
    assert_eq!(leftovers(dest.parent().unwrap()), Vec::<String>::new());
}

#[test]
fn a_folder_that_is_not_the_repos_clone_is_refused_and_left_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let url = bare(tmp.path(), "alpha");
    let other = bare(tmp.path(), "other");
    // A plain folder.
    let plain = tmp.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("notes.txt"), "keep").unwrap();
    let e = ensure_clone(&url, &plain).unwrap_err();
    assert!(
        e.contains("is not a git checkout") && e.contains("never overwrites"),
        "{e}"
    );
    assert_eq!(
        std::fs::read_to_string(plain.join("notes.txt")).unwrap(),
        "keep"
    );
    // A clone of another repo.
    let wrong = tmp.path().join("wrong");
    ensure_clone(&other, &wrong).unwrap();
    let e = ensure_clone(&url, &wrong).unwrap_err();
    assert!(e.contains(&format!("not {url}")), "{e}");
    // A file.
    let file = tmp.path().join("file");
    std::fs::write(&file, "x").unwrap();
    assert!(ensure_clone(&url, &file).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
}

#[test]
fn a_failed_clone_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("work").join("alpha");
    let missing = format!("file://{}", tmp.path().join("nope.git").display());
    let e = ensure_clone(&missing, &dest).unwrap_err();
    assert!(e.starts_with("clone file://"), "{e}");
    assert!(!dest.exists());
    assert_eq!(leftovers(dest.parent().unwrap()), Vec::<String>::new());
}

/// `fx.toml()` with `work_root` and `extra` projects.
fn toml_with(fx: &Fixture, work_root: &Path, extra: &str) -> String {
    format!(
        "work_root = \"{}\"\n{}{extra}",
        work_root.display(),
        fx.toml()
    )
}

#[test]
fn a_repo_project_needs_no_folder_and_resolves_to_the_work_root() {
    let fx = Fixture::new();
    let work = fx.path("work");
    let text = toml_with(&fx, &work, "\n[projects.gamma]\nrepo = \"acme/gamma\"\n");
    let c = load(&fx.write(&text)).unwrap();
    assert_eq!(c.project_dir("gamma"), Some(work.join("gamma")));
    assert_eq!(c.clone_repo("gamma"), Some("acme/gamma"));
    // A `dir` project is unchanged: its folder, never cloned.
    assert_eq!(c.project_dir("alpha"), Some(fx.path("alpha")));
    assert_eq!(c.clone_repo("alpha"), None);
    assert_eq!(c.project_dir("unlisted"), None);
    // The default work root.
    let c = parse("[projects.g]\nrepo = \"a/g\"\n").unwrap();
    let default = crate::config::default_work_root().unwrap();
    assert!(
        default.ends_with("beagle/crew-work"),
        "{}",
        default.display()
    );
    assert_eq!(c.project_dir("g"), Some(default.join("g")));
    assert_eq!(c.resolved().work_root, Some(default));
}

#[test]
fn project_and_work_root_problems() {
    let fx = Fixture::new();
    let work = fx.path("work");
    for (extra, want) in [
        ("\n[projects.g]\nbrains = []\n", "projects.g: needs repo"),
        (
            "\n[projects.g]\nrepo = \"widgets\"\n",
            "projects.g.repo: `widgets`",
        ),
        (
            "\n[projects.g]\nrepo = \"a/g\"\ndir = \"/nonexistent/g\"\n",
            "projects.g.dir: /nonexistent/g is not a folder",
        ),
    ] {
        let p = problems(&fx.write(&toml_with(&fx, &work, extra)));
        assert!(p.len() == 1 && p[0].contains(want), "{extra}: {p:?}");
    }
    // A work root that is a file, or under one.
    std::fs::write(fx.path("afile"), "").unwrap();
    for root in [fx.path("afile"), fx.path("afile").join("w")] {
        let p = problems(&fx.write(&toml_with(&fx, &root, "")));
        assert!(
            p.len() == 1 && p[0].contains("is not a folder crew can make"),
            "{p:?}"
        );
    }
    // Inside (or equal to) crew's state folder.
    let state = fx.path("state");
    for root in [state.clone(), state.join("work")] {
        let c = parse(&toml_with(&fx, &root, "")).unwrap();
        let p = check_with_state(&c, Some(&state));
        assert!(
            p.len() == 1 && p[0].starts_with("work_root:") && p[0].contains("state folder"),
            "{p:?}"
        );
    }
    let c = parse(&toml_with(&fx, &work, "")).unwrap();
    assert_eq!(check_with_state(&c, Some(&state)), Vec::<String>::new());
}

#[test]
fn a_dir_with_a_repo_must_be_that_repos_clone() {
    let fx = Fixture::new();
    let url = bare(fx.dir.path(), "gamma");
    let other = bare(fx.dir.path(), "other");
    let dir = fx.path("gamma");
    ensure_clone(&url, &dir).unwrap();
    let project = |repo: &str| {
        format!(
            "\n[projects.gamma]\nrepo = \"{repo}\"\ndir = \"{}\"\n",
            dir.display()
        )
    };
    let ok = fx.write(&toml_with(&fx, &fx.path("work"), &project(&url)));
    assert!(load(&ok).is_ok());
    let p = problems(&fx.write(&toml_with(&fx, &fx.path("work"), &project(&other))));
    assert!(
        p.len() == 1 && p[0].contains(&format!("not {other}")),
        "{p:?}"
    );
}

/// A lead harness whose crew.toml has a `repo`-only project `gamma`.
pub(super) fn gamma(repo: Option<String>) -> (H, PathBuf) {
    let h = H::new("");
    let url = repo.unwrap_or_else(|| bare(h.fx.dir.path(), "gamma"));
    let work = h.fx.path("work");
    let text = toml_with(
        &h.fx,
        &work,
        &format!("\n[projects.gamma]\nrepo = \"{url}\"\n"),
    );
    let h = h.with_toml(&text);
    h.world.borrow_mut().projects.insert(
        "gamma".to_owned(),
        ScoutProject {
            status: "active".to_owned(),
            current_task: None,
        },
    );
    (h, work.join("gamma"))
}

#[test]
fn start_clones_a_repo_project_then_starts_its_lead_there() {
    let (h, dest) = gamma(None);
    let report = h.start("gamma").unwrap();
    assert!(report[0].contains("lead started"), "{report:?}");
    assert!(
        report
            .iter()
            .any(|l| l.starts_with("gamma: cloned file://")),
        "{report:?}"
    );
    assert!(
        !report.iter().any(|l| l.contains("not in crew.toml")),
        "{report:?}"
    );
    assert_eq!(h.record("gamma").dir, std::fs::canonicalize(&dest).unwrap());
    assert!(dest.join("README.md").exists());
    let clones: Vec<_> = crate::audit::read(&h.state())
        .into_iter()
        .filter(|l| l.action == "project.clone")
        .collect();
    assert_eq!(clones.len(), 1, "{clones:?}");
    assert_eq!(clones[0].result, "ok");
    assert_eq!(clones[0].project, "gamma");
    assert_eq!(clones[0].detail["dir"], dest.display().to_string());
    // Again: the clone is reused, not made again.
    assert_eq!(h.run(Actor::User, |c| c.clone_project("gamma")), Ok(None));
    let n = crate::audit::read(&h.state())
        .iter()
        .filter(|l| l.action == "project.clone")
        .count();
    assert_eq!(n, 1);
}

#[test]
fn start_refuses_a_folder_that_is_not_the_clone_and_starts_nothing() {
    let (h, dest) = gamma(None);
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("mine.txt"), "keep").unwrap();
    let e = h.start("gamma").unwrap_err();
    assert!(e.contains("never overwrites"), "{e}");
    assert_eq!(
        std::fs::read_to_string(dest.join("mine.txt")).unwrap(),
        "keep"
    );
    assert_eq!(h.windows(), 0);
    let lines = crate::audit::read(&h.state());
    let clone = lines.iter().find(|l| l.action == "project.clone").unwrap();
    assert_eq!(clone.result, "error");
}

#[test]
fn a_failed_clone_on_start_leaves_no_folder() {
    let (h, dest) = gamma(Some("file:///nonexistent/gamma.git".to_owned()));
    let e = h.start("gamma").unwrap_err();
    assert!(e.contains("clone file:///nonexistent/gamma.git"), "{e}");
    assert!(!dest.exists());
    assert_eq!(h.windows(), 0);
}
