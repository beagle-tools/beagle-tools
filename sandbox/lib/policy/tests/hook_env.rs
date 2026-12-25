//! The hook binary with its environment filled in: the repo, the plan, a
//! real (temp) checkout for a bare `git push`, an `out/` it can't write,
//! and input it can't read.

#![allow(clippy::unwrap_used)] // a broken fixture should fail loudly

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use beagle_sandbox_policy::json;

static N: AtomicUsize = AtomicUsize::new(0);
const PLAN: &str = include_str!("../../../examples/plan.md");

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "beagle-policy-hook-env-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs the hook with `out` and `repo` on `input`; (exit code, stderr).
fn hook(out: &Path, repo: &Path, input: &[u8]) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_beagle-policy-hook"))
        .env("BEAGLE_SANDBOX_OUT", out)
        .env("BEAGLE_SANDBOX_REPO", repo)
        .env("BEAGLE_SANDBOX_ID", "fix-3f9a")
        .env("BEAGLE_SANDBOX_PLAN", repo.join("plan.md"))
        .env("HOME", "/home/agent")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let o = child.wait_with_output().unwrap();
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn bash_in(cwd: &Path, cmd: &str) -> Vec<u8> {
    format!(
        "{{\"cwd\":{},\"tool_name\":\"Bash\",\"tool_input\":{{\"command\":{}}}}}",
        json::quote(&cwd.display().to_string()),
        json::quote(cmd)
    )
    .into_bytes()
}

/// A checkout at `dir` on `branch`, with the example plan beside it.
fn checkout(dir: &Path, branch: &str) {
    let ok = Command::new("git")
        .args(["init", "--quiet", "-b", branch])
        .arg(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap()
        .success();
    assert!(ok);
    std::fs::write(dir.join("plan.md"), PLAN).unwrap();
}

#[test]
fn input_that_is_not_text_is_refused() {
    let dir = scratch();
    let (code, err) = hook(&dir, &dir, &[0xff, 0xfe, b'{']);
    assert_eq!(code, Some(2));
    assert!(err.contains("can't read the hook input"), "{err}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_bare_push_goes_where_the_checkout_is() {
    let dir = scratch();
    let repo = dir.join("repo");
    checkout(&repo, "sandbox/fix-3f9a/01-retry-policy");
    let (code, err) = hook(&dir, &repo, &bash_in(&repo, "git push"));
    assert_eq!(code, Some(0), "{err}");

    let on_base = dir.join("base");
    checkout(&on_base, "main");
    let (code, err) = hook(&dir, &on_base, &bash_in(&on_base, "git push"));
    assert_eq!(code, Some(2));
    assert!(err.contains("must stop"), "{err}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_plans_base_branch_is_never_a_push_target() {
    let dir = scratch();
    let repo = dir.join("repo");
    checkout(&repo, "sandbox/fix-3f9a/01-retry-policy");
    // `main` is the plan's base: refused even as an explicit refspec.
    let (code, err) = hook(&dir, &repo, &bash_in(&repo, "git push origin HEAD:main"));
    assert_eq!(code, Some(2), "{err}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_stop_it_cannot_record_tells_the_agent_to_write_it() {
    let dir = scratch();
    let missing = dir.join("no-such-out");
    let (code, err) = hook(&missing, &dir, &bash_in(&dir, "sudo ls"));
    assert_eq!(code, Some(2));
    assert!(
        err.contains("stop.json with reason critical_command yourself"),
        "{err}"
    );
    std::fs::remove_dir_all(dir).ok();
}
