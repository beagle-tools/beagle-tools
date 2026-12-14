//! The push guard with real git: a scratch bare remote, a clone, and the
//! hooks installed as `core.hooksPath`.
#![allow(clippy::unwrap_used)] // a broken fixture should fail loudly

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{hook_body, install, PushPolicy};

/// A bare remote with one commit on `main` and a `feature` branch, and a
/// clone of it whose git runs the guard built from `refuse_force`.
fn setup(refuse_force: bool) -> (tempfile::TempDir, PathBuf, PathBuf) {
    setup_with(refuse_force, &[])
}

/// [`setup`] with the remote at `acme/widgets.git` and `allow_main` in the
/// guard.
fn setup_with(refuse_force: bool, allow_main: &[String]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let hooks = root.path().join("hooks");
    let body = hook_body(&PushPolicy {
        who: "beagle crew",
        protected: &[],
        refuse_force,
        allow_main,
    });
    install(&hooks, &body).unwrap();
    let sh = |cmd: &str| {
        let out = Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{cmd}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    sh("mkdir -p acme && git init -q --bare -b main acme/widgets.git");
    sh(
        "git clone -q acme/widgets.git clone 2>/dev/null && cd clone && \
        git -c user.email=t@t -c user.name=t commit -q --allow-empty -m init && \
        git push -q origin HEAD:main && git checkout -q -b feature && \
        git -c user.email=t@t -c user.name=t commit -q --allow-empty -m one && \
        git push -q origin feature",
    );
    let clone = root.path().join("clone");
    (root, hooks, clone)
}

/// `git <args>` in `clone` with the guard as hooksPath.
fn git(hooks: &Path, clone: &Path, args: &str) -> (bool, String) {
    let out = Command::new("sh")
        .arg("-c")
        .arg(format!("git {args}"))
        .current_dir(clone)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.hooksPath")
        .env("GIT_CONFIG_VALUE_0", hooks)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn commit(hooks: &Path, clone: &Path, msg: &str) {
    let (ok, err) = git(
        hooks,
        clone,
        &format!("-c user.email=t@t -c user.name=t commit -q --allow-empty -m {msg}"),
    );
    assert!(ok, "{err}");
}

#[test]
fn fast_forward_branch_pushes_pass() {
    let (_root, hooks, clone) = setup(true);
    commit(&hooks, &clone, "two");
    let (ok, err) = git(&hooks, &clone, "push -q origin feature");
    assert!(ok, "{err}");
}

#[test]
fn force_pushes_are_refused_however_spelled() {
    let (_root, hooks, clone) = setup(true);
    let (ok, _) = git(&hooks, &clone, "reset -q --hard HEAD~1");
    assert!(ok);
    commit(&hooks, &clone, "rewritten");
    for args in [
        "push -q origin feature --force",
        "push -q origin +feature",
        "push -q --force-with-lease origin feature",
    ] {
        let (ok, err) = git(&hooks, &clone, args);
        assert!(!ok, "{args} went through");
        assert!(
            err.contains("beagle crew: BLOCKED non-fast-forward"),
            "{args}: {err}"
        );
    }
}

#[test]
fn deletes_and_main_are_refused() {
    let (_root, hooks, clone) = setup(true);
    let (ok, err) = git(&hooks, &clone, "push -q origin :feature");
    assert!(
        !ok && err.contains("BLOCKED deleting refs/heads/feature"),
        "{err}"
    );
    let (ok, err) = git(&hooks, &clone, "push -q origin HEAD:main");
    assert!(!ok && err.contains("BLOCKED push to main"), "{err}");
}

#[test]
fn without_refuse_force_only_main_is_guarded() {
    let (_root, hooks, clone) = setup(false);
    let (ok, _) = git(&hooks, &clone, "reset -q --hard HEAD~1");
    assert!(ok);
    commit(&hooks, &clone, "rewritten");
    let (ok, err) = git(&hooks, &clone, "push -q --force origin feature");
    assert!(ok, "{err}");
}

#[test]
fn the_policy_is_sanitised_into_the_hook() {
    let body = hook_body(&PushPolicy {
        who: "x'; rm -rf /",
        protected: &["acme".to_owned(), "wid'gets;rm".to_owned()],
        refuse_force: true,
        allow_main: &[
            "Acme/Widgets".to_owned(),
            "a'b/c;d".to_owned(),
            "noslash".to_owned(),
            "../x".to_owned(),
        ],
    });
    assert!(body.contains("ALLOW_MAIN='acme/widgets ab/cd'"), "{body}");
    assert!(body.contains("PROTECTED_ORGS='acme widgetsrm'"), "{body}");
    assert!(body.contains("WHO='x rm -rf '"), "{body}");
    assert!(body.contains("REFUSE_FORCE='1'"));
    assert!(!body.contains("__GUARD_"));
}

#[test]
fn allow_main_lets_that_repo_push_main_fast_forward_only() {
    let (_root, hooks, clone) = setup_with(true, &["acme/widgets".to_owned()]);
    let (ok, _) = git(&hooks, &clone, "checkout -q main");
    assert!(ok);
    commit(&hooks, &clone, "two");
    let (ok, err) = git(&hooks, &clone, "push -q origin main");
    assert!(ok, "{err}");
    // Still no force push or delete, even of main.
    let (ok, _) = git(&hooks, &clone, "reset -q --hard HEAD~1");
    assert!(ok);
    commit(&hooks, &clone, "rewritten");
    let (ok, err) = git(&hooks, &clone, "push -q --force origin main");
    assert!(!ok && err.contains("BLOCKED non-fast-forward"), "{err}");
    let (ok, err) = git(&hooks, &clone, "push -q origin :feature");
    assert!(!ok && err.contains("BLOCKED deleting"), "{err}");
}

#[test]
fn allow_main_for_another_repo_changes_nothing() {
    for other in ["acme/gadgets", "other/widgets", "acme/widgets-x"] {
        let (_root, hooks, clone) = setup_with(true, &[other.to_owned()]);
        let (ok, _) = git(&hooks, &clone, "checkout -q main");
        assert!(ok);
        commit(&hooks, &clone, "two");
        let (ok, err) = git(&hooks, &clone, "push -q origin main");
        assert!(
            !ok && err.contains("BLOCKED push to main"),
            "{other}: {err}"
        );
    }
}
