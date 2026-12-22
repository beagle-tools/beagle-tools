//! The world `sbx-pr`'s tests run in: a temp bare repo (real git) and a
//! fake `gh` on `PATH` that records its calls and hands out PR numbers
//! from 101. No GitHub.

#![allow(dead_code, clippy::expect_used, clippy::unwrap_used, clippy::panic)] // shared by several test binaries

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use beagle_sandbox_policy::stack::Record;

pub const PLAN: &str = include_str!("../../../../examples/plan.md");
pub const ID: &str = "fix-3f9a";

/// One test at a time: a fake script written while another thread forks
/// can fail to exec ("text file busy").
pub static SERIAL: Mutex<()> = Mutex::new(());
static N: AtomicUsize = AtomicUsize::new(0);

const FAKE_GH: &str = r#"#!/bin/sh
d="$FAKE_GH_DIR"
# `deny` holds how many calls the proxy still refuses.
n=$(cat "$d/deny" 2>/dev/null || echo 0)
if [ "$n" -gt 0 ]; then
  echo $((n - 1)) > "$d/deny"; echo "$1 $2 denied" >> "$d/calls"
  echo 'Post "https://api.github.com/graphql": Forbidden' >&2; exit 1
fi
# `fail` makes every call fail for a reason other than the proxy.
if [ -f "$d/fail" ]; then echo "$1 $2 failed" >> "$d/calls"; echo "gh: boom" >&2; exit 1; fi
cmd="$1 $2"; shift 2
num=""; base=""; head=""; body=""
if [ "$cmd" = "pr edit" ]; then num="$1"; shift; fi
while [ $# -gt 0 ]; do
  case "$1" in
    --base) base="$2"; shift ;;
    --head) head="$2"; shift ;;
    --body) body="$2"; shift ;;
  esac
  shift
done
echo "$cmd num=$num base=$base head=$head" >> "$d/calls"
case "$cmd" in
  "pr create")
    n=$(( $(cat "$d/count" 2>/dev/null || echo 100) + 1 )); echo "$n" > "$d/count"
    printf '%s' "$body" > "$d/body-$n.md"
    echo "https://github.com/acme/widgets/pull/$n" ;;
  "pr edit")
    # `edit-fail` refuses body edits only.
    if [ -f "$d/edit-fail" ]; then echo "edit refused" >&2; exit 1; fi
    printf '%s' "$body" > "$d/body-$num.md" ;;
  # `list` holds the URL of an already-open PR, if any.
  "pr list") cat "$d/list" 2>/dev/null; echo "" ;;
esac
"#;

pub struct World {
    pub root: PathBuf,
}

impl World {
    pub fn new() -> World {
        World::with_plan(PLAN)
    }

    /// A world whose plan is `plan`.
    pub fn with_plan(plan: &str) -> World {
        let root = std::env::temp_dir().join(format!(
            "sbx-pr-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        for d in ["bin", "gh", "out", "home"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        let gh = root.join("bin/gh");
        fs::write(&gh, FAKE_GH).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(root.join("plan.md"), plan).unwrap();
        let w = World { root };
        w.git(
            &w.root,
            &["init", "--quiet", "--bare", "-b", "main", "origin.git"],
        );
        let seed = w.root.join("seed");
        w.git(&w.root, &["clone", "--quiet", "origin.git", "seed"]);
        fs::write(seed.join("README.md"), "widgets\n").unwrap();
        w.git(&seed, &["add", "-A"]);
        w.git(&seed, &["commit", "--quiet", "-m", "init"]);
        w.git(&seed, &["push", "--quiet", "origin", "HEAD:main"]);
        w.git(&w.root, &["clone", "--quiet", "origin.git", "work"]);
        w
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn env(&self, cmd: &mut Command) {
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        cmd.env("PATH", path)
            .env("HOME", self.root.join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "bot")
            .env("GIT_AUTHOR_EMAIL", "bot@example.com")
            .env("GIT_COMMITTER_NAME", "bot")
            .env("GIT_COMMITTER_EMAIL", "bot@example.com")
            .env("FAKE_GH_DIR", self.root.join("gh"))
            .env("SBX_PR_RETRY_SECS", "0")
            .env("BEAGLE_SANDBOX_ID", ID)
            .env("BEAGLE_SANDBOX_REPO", self.work())
            .env("BEAGLE_SANDBOX_OUT", self.root.join("out"))
            .env("BEAGLE_SANDBOX_PLAN", self.root.join("plan.md"));
    }

    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.current_dir(dir).args(args);
        self.env(&mut cmd);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Runs sbx-pr; (success, stdout + stderr).
    pub fn sbx(&self, args: &[&str]) -> (bool, String) {
        self.sbx_with(args, &[])
    }

    /// Runs sbx-pr with `vars` set on top of the world's environment.
    pub fn sbx_with(&self, args: &[&str], vars: &[(&str, &str)]) -> (bool, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sbx-pr"));
        cmd.current_dir(self.work()).args(args);
        self.env(&mut cmd);
        cmd.envs(vars.iter().copied());
        let out = cmd.output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), text)
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.sbx(args);
        assert!(ok, "sbx-pr {args:?} failed: {text}");
        text
    }

    pub fn commit(&self, file: &str, text: &str) {
        fs::write(self.work().join(file), text).unwrap();
        self.git(&self.work(), &["add", "-A"]);
        self.git(&self.work(), &["commit", "--quiet", "-m", file]);
    }

    pub fn sha(&self, r: &str) -> String {
        self.git(&self.work(), &["rev-parse", r])
    }

    pub fn remote_sha(&self, b: &str) -> String {
        self.git(&self.root.join("origin.git"), &["rev-parse", b])
    }

    pub fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("gh/calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub fn body(&self, n: u64) -> String {
        fs::read_to_string(self.root.join(format!("gh/body-{n}.md"))).unwrap()
    }

    pub fn record(&self) -> Record {
        Record::parse(&fs::read_to_string(self.root.join("out/stack.json")).unwrap()).unwrap()
    }

    /// Opens all three PRs of the example plan.
    pub fn three(&self) {
        for (name, file) in [
            ("01-retry-policy", "policy.rs"),
            ("02-client-retries", "client.rs"),
            ("03-docs", "http.md"),
        ] {
            self.ok(&["start", name]);
            self.commit(file, name);
            self.ok(&["open"]);
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn b(name: &str) -> String {
    format!("sandbox/{ID}/{name}")
}
