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
            "GitHub.com/Acme/Widgets".to_owned(),
            "h'x/a'b/c;d".to_owned(),
            "acme/widgets".to_owned(),
            "h/../x".to_owned(),
        ],
    });
    assert!(
        body.contains("ALLOW_MAIN='github.com/acme/widgets hx/ab/cd'"),
        "{body}"
    );
    assert!(body.contains("PROTECTED_ORGS='acme widgetsrm'"), "{body}");
    assert!(body.contains("WHO='x rm -rf '"), "{body}");
    assert!(body.contains("REFUSE_FORCE='1'"));
    assert!(!body.contains("__GUARD_"));
}

/// Runs the installed pre-push hook in `clone` for a push of `lsha` over
/// `rsha` to `main` at `url`, as git would.
fn pre_push(hooks: &Path, clone: &Path, url: &str, lsha: &str, rsha: &str) -> (bool, String) {
    let mut child = Command::new("sh")
        .arg(hooks.join("pre-push"))
        .args(["origin", url])
        .current_dir(clone)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let line = format!("refs/heads/main {lsha} refs/heads/main {rsha}\n");
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), line.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn sha(hooks: &Path, clone: &Path, rev: &str) -> String {
    let out = Command::new("git")
        .args(["rev-parse", rev])
        .current_dir(clone)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.hooksPath")
        .env("GIT_CONFIG_VALUE_0", hooks)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

const NEW: &str = "0000000000000000000000000000000000000000";

#[test]
fn allow_main_needs_that_host_and_repo_exactly() {
    let (_root, hooks, clone) = setup_with(true, &["github.com/acme/widgets".to_owned()]);
    let main = sha(&hooks, &clone, "main");
    for url in [
        "https://github.com/acme/widgets.git",
        "https://GitHub.com/Acme/Widgets/",
        "https://x-access-token@github.com/acme/widgets",
        "git@github.com:acme/widgets.git",
        "ssh://git@github.com:22/acme/widgets",
    ] {
        let (ok, err) = pre_push(&hooks, &clone, url, &main, NEW);
        assert!(ok, "{url}: {err}");
    }
    for url in [
        "https://git.example.com/acme/widgets.git",
        "git@git.example.com:acme/widgets.git",
        "https://github.com.example.com/acme/widgets",
        "https://git.example.com/github.com/acme/widgets",
        "https://github.com/acme/widgets/extra",
        "https://github.com/other/widgets",
        "work:acme/widgets",
        "/tmp/github.com/acme/widgets.git",
        "file:///tmp/github.com/acme/widgets",
        "https://github.com",
    ] {
        let (ok, err) = pre_push(&hooks, &clone, url, &main, NEW);
        assert!(!ok && err.contains("BLOCKED push to main"), "{url}: {err}");
    }
}

#[test]
fn an_ssh_alias_is_its_own_host() {
    let (_root, hooks, clone) = setup_with(true, &["work/acme/widgets".to_owned()]);
    let main = sha(&hooks, &clone, "main");
    for url in ["work:acme/widgets.git", "git@work:acme/widgets"] {
        assert!(pre_push(&hooks, &clone, url, &main, NEW).0, "{url}");
    }
    let (ok, _) = pre_push(&hooks, &clone, "git@github.com:acme/widgets", &main, NEW);
    assert!(!ok);
}

#[test]
fn allowed_main_is_still_fast_forward_only() {
    let (_root, hooks, clone) = setup_with(true, &["github.com/acme/widgets".to_owned()]);
    let url = "https://github.com/acme/widgets";
    let (main, feature) = (sha(&hooks, &clone, "main"), sha(&hooks, &clone, "feature"));
    // feature is main plus one: a fast-forward passes, the reverse is a force.
    assert!(pre_push(&hooks, &clone, url, &feature, &main).0);
    let (ok, err) = pre_push(&hooks, &clone, url, &main, &feature);
    assert!(!ok && err.contains("BLOCKED non-fast-forward"), "{err}");
    let (ok, err) = pre_push(&hooks, &clone, url, NEW, &main);
    assert!(!ok && err.contains("BLOCKED deleting"), "{err}");
}

#[test]
fn allow_main_never_covers_a_local_remote() {
    let (_root, hooks, clone) = setup_with(true, &["github.com/acme/widgets".to_owned()]);
    let (ok, _) = git(&hooks, &clone, "checkout -q main");
    assert!(ok);
    commit(&hooks, &clone, "two");
    let (ok, err) = git(&hooks, &clone, "push -q origin main");
    assert!(!ok && err.contains("BLOCKED push to main"), "{err}");
}
