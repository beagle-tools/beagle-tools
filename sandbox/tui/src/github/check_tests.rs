//! `auth check-github -- <cmd>` only runs in a checkout of the named repo:
//! the origin match, git's answer in temp repos, and refusals that run
//! nothing (no git, no gh, no Keychain, no GitHub).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode};

use serde_json::Value;
use time::OffsetDateTime;

use super::check::{check_github, check_github_user, origin_is, push_origin, CheckGithub};
use super::tests::Fake;
use super::user::Gh;
use super::{Http, Repo, Secret};

/// Panics if called: a refused check must not reach GitHub or gh.
struct Untouched;

impl Http for Untouched {
    fn send(
        &self,
        m: &str,
        p: &str,
        _: &Secret,
        _: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        panic!("GitHub called: {m} {p}");
    }
}

impl Gh for Untouched {
    fn run(&self, args: &[&str], _: Option<&Secret>) -> Result<String, String> {
        panic!("gh called: {args:?}");
    }
}

fn push_to_main() -> CheckGithub {
    CheckGithub {
        repo: "me/x".into(),
        login: None,
        command: ["git", "push", "origin", "HEAD:main"]
            .map(OsString::from)
            .to_vec(),
    }
}

/// A fresh repo in a temp folder with `origin` set to `url` (if any).
fn repo_with_origin(url: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q"]);
    if let Some(url) = url {
        git(&["remote", "add", "origin", url]);
    }
    dir
}

#[test]
fn origin_must_be_the_repo_over_https() {
    let repo = Repo::parse("me/x").unwrap();
    for ok in [
        "https://github.com/me/x",
        "https://github.com/me/x.git",
        "https://github.com/me/x/",
        "HTTPS://GitHub.com/Me/X.git",
    ] {
        assert!(origin_is(ok, &repo), "{ok}");
    }
    for no in [
        "https://github.com/me/xy",
        "https://github.com/me/x.git.git",
        "https://github.com/someone/x",
        "https://github.com/me/x/extra",
        "https://example.com/me/x",
        "https://github.com.evil/me/x",
        "git@github.com:me/x.git",
        "ssh://git@github.com/me/x.git",
        "",
        "https://github.com/",
    ] {
        assert!(!origin_is(no, &repo), "{no}");
    }
}

#[test]
fn push_origin_reads_git_in_the_folder() {
    let other = repo_with_origin(Some("https://github.com/beagle/other.git"));
    assert_eq!(
        push_origin(other.path()).unwrap(),
        "https://github.com/beagle/other.git"
    );
    assert!(push_origin(repo_with_origin(None).path()).is_err());
    let plain = tempfile::tempdir().unwrap();
    assert!(push_origin(plain.path()).is_err());
}

/// Runs both modes with the folder's real origin; the command must not run.
fn refused(dir: &Path) -> Vec<String> {
    let args = push_to_main();
    let origin = || push_origin(dir);
    let mut run = |c: &mut Command| -> std::io::Result<Option<i32>> {
        panic!("ran {:?}", c.get_program());
    };
    let mut errs = Vec::new();
    for user in [false, true] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = if user {
            check_github_user(
                &Untouched, "me", &args, &origin, &mut run, &mut out, &mut err,
            )
        } else {
            let now = OffsetDateTime::UNIX_EPOCH;
            let store = Fake::default();
            check_github(
                &store, &Untouched, &args, now, &origin, &mut run, &mut out, &mut err,
            )
        };
        assert_eq!(code, ExitCode::FAILURE);
        assert_eq!(String::from_utf8(out).unwrap(), "");
        errs.push(String::from_utf8(err).unwrap());
    }
    errs
}

#[test]
fn a_checkout_of_another_repo_refuses_without_running_git() {
    let other = repo_with_origin(Some("https://github.com/beagle/other.git"));
    for err in refused(other.path()) {
        assert!(
            err.contains("origin is https://github.com/beagle/other.git"),
            "{err}"
        );
        assert!(err.contains("not https://github.com/me/x"), "{err}");
        assert!(err.contains("nothing was run"), "{err}");
    }
    // An SSH clone of the right repo would push with your own key.
    let ssh = repo_with_origin(Some("git@github.com:me/x.git"));
    assert_eq!(refused(ssh.path()).len(), 2);
    // Not a checkout, or no origin.
    let plain = tempfile::tempdir().unwrap();
    for err in refused(plain.path()) {
        assert!(err.contains("no git remote `origin`"), "{err}");
    }
    let bare = repo_with_origin(None);
    assert_eq!(refused(bare.path()).len(), 2);
}

#[test]
fn without_a_command_the_origin_is_not_asked() {
    let args = CheckGithub {
        repo: "me/x".into(),
        login: None,
        command: Vec::new(),
    };
    let origin = || -> Result<String, String> { panic!("origin asked") };
    let mut run = |_: &mut Command| -> std::io::Result<Option<i32>> { panic!("ran") };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    // No App stored: fails on the store, after the guard let it through.
    let store = Fake::default();
    let now = OffsetDateTime::UNIX_EPOCH;
    let code = check_github(
        &store, &Untouched, &args, now, &origin, &mut run, &mut out, &mut err,
    );
    assert_eq!(code, ExitCode::FAILURE);
}
