//! `sbx-pr` end to end against a temp bare repo (real git) and a fake
//! `gh` on `PATH` that records its calls and hands out PR numbers from 101.
//! No GitHub.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use beagle_sandbox_policy::stack::Record;

const PLAN: &str = include_str!("../../../examples/plan.md");
const ID: &str = "fix-3f9a";

/// One test at a time: a fake script written while another thread forks
/// can fail to exec ("text file busy").
static SERIAL: Mutex<()> = Mutex::new(());
static N: AtomicUsize = AtomicUsize::new(0);

const FAKE_GH: &str = r#"#!/bin/sh
d="$FAKE_GH_DIR"
# `deny` holds how many calls the proxy still refuses.
n=$(cat "$d/deny" 2>/dev/null || echo 0)
if [ "$n" -gt 0 ]; then
  echo $((n - 1)) > "$d/deny"; echo "$1 $2 denied" >> "$d/calls"
  echo 'Post "https://api.github.com/graphql": Forbidden' >&2; exit 1
fi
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
  "pr edit") printf '%s' "$body" > "$d/body-$num.md" ;;
  "pr list") echo "" ;;
esac
"#;

struct World {
    root: PathBuf,
}

impl World {
    fn new() -> World {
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
        fs::write(root.join("plan.md"), PLAN).unwrap();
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

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    fn env(&self, cmd: &mut Command) {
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

    fn git(&self, dir: &Path, args: &[&str]) -> String {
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
    fn sbx(&self, args: &[&str]) -> (bool, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sbx-pr"));
        cmd.current_dir(self.work()).args(args);
        self.env(&mut cmd);
        let out = cmd.output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), text)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.sbx(args);
        assert!(ok, "sbx-pr {args:?} failed: {text}");
        text
    }

    fn commit(&self, file: &str, text: &str) {
        fs::write(self.work().join(file), text).unwrap();
        self.git(&self.work(), &["add", "-A"]);
        self.git(&self.work(), &["commit", "--quiet", "-m", file]);
    }

    fn sha(&self, r: &str) -> String {
        self.git(&self.work(), &["rev-parse", r])
    }

    fn remote_sha(&self, b: &str) -> String {
        self.git(&self.root.join("origin.git"), &["rev-parse", b])
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("gh/calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn body(&self, n: u64) -> String {
        fs::read_to_string(self.root.join(format!("gh/body-{n}.md"))).unwrap()
    }

    fn record(&self) -> Record {
        Record::parse(&fs::read_to_string(self.root.join("out/stack.json")).unwrap()).unwrap()
    }

    /// Opens all three PRs of the example plan.
    fn three(&self) {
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

fn b(name: &str) -> String {
    format!("sandbox/{ID}/{name}")
}

#[test]
fn three_stacked_drafts_each_based_on_the_one_before() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    let main = w.remote_sha("main");
    let one = w.remote_sha(&b("01-retry-policy"));
    let two = w.remote_sha(&b("02-client-retries"));
    let three = w.remote_sha(&b("03-docs"));
    assert_eq!(w.sha(&format!("{one}~1")), main, "01 is one commit on main");
    assert_eq!(w.sha(&format!("{two}~1")), one, "02 is one commit on 01");
    assert_eq!(w.sha(&format!("{three}~1")), two, "03 is one commit on 02");

    let creates: Vec<String> = w
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("pr create"))
        .collect();
    assert_eq!(
        creates,
        [
            format!("pr create num= base=main head={}", b("01-retry-policy")),
            format!(
                "pr create num= base={} head={}",
                b("01-retry-policy"),
                b("02-client-retries")
            ),
            format!(
                "pr create num= base={} head={}",
                b("02-client-retries"),
                b("03-docs")
            ),
        ]
    );
    // Opening 03 rewrote every body, so 01 lists all three.
    let first = w.body(101);
    assert!(first.contains("**Plan:** fix-retry"), "{first}");
    assert!(first.contains("(this PR)"));
    for n in [101, 102, 103] {
        assert!(first.contains(&format!("[#{n}](https://github.com/acme/widgets/pull/{n})")));
    }
    assert!(w.body(103).contains("| **03 →** | **[#103]("));

    let r = w.record();
    assert_eq!(r.sandbox, ID);
    let urls: Vec<String> = r.prs.iter().filter_map(|p| p.url.clone()).collect();
    assert_eq!(urls.len(), 3);
    assert!(urls[2].ends_with("/pull/103"));
    let status = w.ok(&["status"]);
    assert!(
        status.contains("sandbox/fix-3f9a/02-client-retries: draft #102"),
        "{status}"
    );
}

#[test]
fn start_needs_the_previous_branch_and_a_plan_entry() {
    let _g = SERIAL.lock();
    let w = World::new();
    let (ok, text) = w.sbx(&["start", "02-client-retries"]);
    assert!(
        !ok && text.contains("sbx-pr start 01-retry-policy"),
        "{text}"
    );
    let (ok, text) = w.sbx(&["start", "09-nope"]);
    assert!(!ok && text.contains("not a ## PRs line"), "{text}");
    w.ok(&["start", "01-retry-policy"]);
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok && text.contains("no commits"), "{text}");
    w.commit("a.rs", "a");
    w.ok(&["start", "02-client-retries"]);
    w.commit("b.rs", "b");
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok && text.contains("open 01-retry-policy first"), "{text}");
    // Starting an existing branch just checks it out.
    let again = w.ok(&["start", "01-retry-policy"]);
    assert!(again.contains("already existed"), "{again}");
    assert!(w.calls().is_empty(), "no PR was opened");
}

#[test]
fn restack_rebases_later_branches_and_force_pushes_only_them() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    let main = w.remote_sha("main");
    // A review fix on 01 leaves 02 and 03 behind.
    w.git(&w.work(), &["checkout", "--quiet", &b("01-retry-policy")]);
    w.commit("policy.rs", "01 fixed");
    let out = w.ok(&["restack"]);
    assert!(out.contains("restacked 2 branch(es)"), "{out}");
    let one = w.remote_sha(&b("01-retry-policy"));
    let two = w.remote_sha(&b("02-client-retries"));
    let three = w.remote_sha(&b("03-docs"));
    assert_eq!(one, w.sha(&b("01-retry-policy")), "the fix was pushed");
    assert_eq!(w.sha(&format!("{two}~1")), one, "02 sits on the new 01");
    assert_eq!(w.sha(&format!("{three}~1")), two, "03 sits on the new 02");
    assert_eq!(w.remote_sha("main"), main, "the base never moves");
    let head = w.git(&w.work(), &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(head, b("01-retry-policy"), "back where it started");
    let again = w.ok(&["restack"]);
    assert!(
        again.contains("restacked 0 branch(es); pushed nothing"),
        "{again}"
    );
}

#[test]
fn restack_stops_on_a_conflict_without_pushing() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.three();
    let two = w.remote_sha(&b("02-client-retries"));
    w.git(&w.work(), &["checkout", "--quiet", &b("01-retry-policy")]);
    w.commit("client.rs", "01 touches the client too");
    let (ok, text) = w.sbx(&["restack"]);
    assert!(
        !ok && text.contains("conflicts; nothing was pushed"),
        "{text}"
    );
    assert_eq!(w.remote_sha(&b("02-client-retries")), two);
    let status = w.git(&w.work(), &["status", "--porcelain"]);
    assert!(status.is_empty(), "the rebase was aborted: {status}");
}

#[test]
fn refuses_a_stack_file_from_another_sandbox() {
    let _g = SERIAL.lock();
    let w = World::new();
    fs::write(
        w.root.join("out/stack.json"),
        "{\"sandbox\": \"other-0000\", \"base\": \"main\", \"prs\": []}",
    )
    .unwrap();
    let (ok, text) = w.sbx(&["status"]);
    assert!(
        !ok && text.contains("belongs to sandbox other-0000"),
        "{text}"
    );
    let (ok, text) = w.sbx(&["merge"]);
    assert!(!ok && text.contains("usage"), "{text}");
}

#[test]
fn a_proxy_denial_is_retried_once_then_named_as_the_proxy() {
    let _g = SERIAL.lock();
    let w = World::new();
    w.ok(&["start", "01-retry-policy"]);
    w.commit("policy.rs", "01");
    // Refused once (the proxy mid-change): the retry goes through.
    fs::write(w.root.join("gh/deny"), "1").unwrap();
    let out = w.ok(&["open"]);
    assert!(out.contains("opened draft #101"), "{out}");
    assert_eq!(w.calls()[0], "pr list denied");

    // Refused every time: the error is the proxy's, not the login's.
    w.ok(&["start", "02-client-retries"]);
    w.commit("client.rs", "02");
    fs::write(w.root.join("gh/deny"), "99").unwrap();
    let (ok, text) = w.sbx(&["open"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("proxy refused the connection to api.github.com"),
        "{text}"
    );
    assert!(text.contains("not blocked_auth"), "{text}");
    assert!(
        text.contains(&format!("beagle sandbox net {ID} allow api.github.com")),
        "{text}"
    );
    let denied = w.calls().iter().filter(|c| c.ends_with("denied")).count();
    assert_eq!(denied, 3, "one refusal, then two for 02 (one retry)");
}
