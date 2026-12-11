//! Tests for `net <id> block|allow|rules`: domain checks, list edits,
//! the reload, and the CLI words, against a fake runtime. Never runs podman.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use super::podman::write_run_files;
use super::rules::{
    add, change, drop_covered, entries, parse_host, plan_change, rules, Action, Change, CHANGE_LOG,
};
use crate::cli::{parse, Command};
use crate::image::Runtime;

/// Records every call. `podman logs` prints one read error per entry in
/// `errors`; `exec` exits the next of `exec_codes`, then `exec_code`, and
/// when `fail_open` adds one read error.
pub(super) struct Fake {
    pub calls: Vec<Vec<String>>,
    pub logs_code: i32,
    pub exec_code: i32,
    pub exec_codes: VecDeque<i32>,
    pub fail_open: bool,
    pub errors: usize,
}

impl Runtime for Fake {
    fn run(&mut self, _: &str, _: &[OsString]) -> io::Result<Option<i32>> {
        panic!("rules should capture podman's output")
    }

    fn output(&mut self, program: &str, args: &[OsString]) -> io::Result<(Option<i32>, String)> {
        assert_eq!(program, "podman");
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let answer = match args[0].as_str() {
            "logs" => (
                Some(self.logs_code),
                "ERROR: Can not open file /etc/squid/beagle/block.txt\n".repeat(self.errors),
            ),
            "exec" => {
                if self.fail_open {
                    self.errors += 1;
                }
                let code = self.exec_codes.pop_front().unwrap_or(self.exec_code);
                (Some(code), String::new())
            }
            other => panic!("unexpected podman {other}"),
        };
        self.calls.push(args);
        Ok(answer)
    }
}

pub(super) fn fake() -> Fake {
    Fake {
        calls: Vec::new(),
        logs_code: 0,
        exec_code: 0,
        exec_codes: VecDeque::new(),
        fail_open: false,
        errors: 1, // an old error from before the change doesn't count
    }
}

/// A run folder as `net up` leaves it.
pub(super) fn run_folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_run_files(dir.path(), "t1", &[]).unwrap();
    dir
}

pub(super) fn apply(
    rt: &mut Fake,
    run: &Path,
    action: Action,
    input: &str,
) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let c = Change {
        run,
        id: "t1",
        action,
        input,
    };
    let code = change(rt, c, Duration::ZERO, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn list(run: &Path, file: &str) -> String {
    fs::read_to_string(run.join("net").join(file)).unwrap()
}

/// `podman exec` of the list helper asking whether `file` covers `host`.
pub(super) fn helper_check(file: &str, host: &str) -> Vec<String> {
    let list = format!("/etc/squid/beagle/{file}");
    [
        "exec",
        "sbx-t1-squid",
        "/bin/sh",
        "/etc/squid/beagle/list-acl.sh",
        &list,
        "-",
        host,
    ]
    .map(str::to_owned)
    .to_vec()
}

#[cfg(unix)]
fn inode(path: &Path) -> u64 {
    std::os::unix::fs::MetadataExt::ino(&fs::metadata(path).unwrap())
}

#[test]
fn only_host_names_and_leading_dot_domains_are_accepted() {
    assert_eq!(parse_host("API.GitHub.com").unwrap(), "api.github.com");
    assert_eq!(parse_host(".github.com").unwrap(), ".github.com");
    for bad in [
        "",
        "github",
        "*.github.com",
        "github.*",
        "a.com\n.evil.com",
        "a.com evil.com",
        "a.com/x",
        "a.com:443",
        "10.0.0.1",
        "..github.com",
        "-a.com",
        "a_b.com",
        "\"a.com\"",
        "a.com#x",
        "all",
        "/etc/passwd",
        "a.com\r",
    ] {
        let e = parse_host(bad).unwrap_err();
        assert!(e.contains("is not a domain"), "{bad:?}: {e}");
        assert!(!e.contains('\n'), "the error escapes the input: {e}");
    }
}

#[test]
fn lists_gain_and_lose_rules_without_overlaps() {
    let list = "# c\n.invalid\nwww.example.com\napi.github.com\n";
    // `.example.com` replaces the www rule it covers.
    let wide = add(list, ".example.com").unwrap();
    assert_eq!(
        entries(&wide),
        [".invalid", "api.github.com", ".example.com"]
    );
    assert!(wide.starts_with("# c\n"));
    assert_eq!(add(&wide, "a.b.example.com"), None);
    assert_eq!(add(&wide, "example.com"), None);
    let (kept, dropped) = drop_covered(&wide, ".example.com");
    assert_eq!(dropped, [".example.com"]);
    assert_eq!(entries(&kept), [".invalid", "api.github.com"]);
    // The placeholder is never dropped.
    assert_eq!(drop_covered(&kept, ".invalid").1, Vec::<String>::new());
}

#[test]
fn allowing_under_a_wider_block_is_refused() {
    let e = plan_change(
        ".invalid\n.github.com\n",
        "",
        Action::Allow,
        "api.github.com",
    )
    .unwrap_err();
    assert!(e.contains("blocked by `.github.com`"), "{e}");
    let (block, allow, said) = plan_change(
        ".invalid\napi.github.com\n",
        "api.github.com\n",
        Action::Allow,
        "api.github.com",
    )
    .unwrap();
    assert_eq!(block.as_deref(), Some(".invalid\n"));
    assert_eq!(allow, None);
    assert_eq!(said, "unblocked api.github.com");
}

#[test]
fn block_edits_in_place_checks_the_proxy_without_a_reload_and_logs() {
    let dir = run_folder();
    let run = dir.path();
    let block = run.join("net/block.txt");
    #[cfg(unix)]
    let before = inode(&block);
    let mut rt = fake();
    let (code, out, err) = apply(&mut rt, run, Action::Block, "API.github.com");
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(
        out.contains("blocked api.github.com; live in the proxy"),
        "{out}"
    );
    assert_eq!(
        entries(&list(run, "block.txt")),
        [".invalid", "api.github.com"]
    );
    #[cfg(unix)]
    assert_eq!(inode(&block), before, "block.txt must be edited in place");
    // No `squid -k reconfigure`: it denied requests in flight (task 26).
    assert_eq!(rt.calls, [helper_check("block.txt", "api.github.com")]);
    let log = fs::read_to_string(run.join(CHANGE_LOG)).unwrap();
    let line: serde_json::Value = serde_json::from_str(log.trim()).unwrap();
    assert_eq!(line["action"], "block");
    assert_eq!(line["host"], "api.github.com");
    assert_eq!(line["applied"], true);

    // Blocking it again changes nothing and doesn't reload.
    let mut rt = fake();
    let (code, out, _) = apply(&mut rt, run, Action::Block, "api.github.com");
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.contains("already blocked"), "{out}");
    assert_eq!(rt.calls, Vec::<Vec<String>>::new());

    // Allowing lifts it; it's already on the default allowlist.
    let allow_before = list(run, "allow.txt");
    let mut rt = fake();
    rt.exec_codes = [1, 0].into(); // not in block.txt, in allow.txt
    let (code, out, err) = apply(&mut rt, run, Action::Allow, "api.github.com");
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(
        out.contains("unblocked api.github.com; live in the proxy"),
        "{out}"
    );
    assert_eq!(
        rt.calls,
        [
            helper_check("block.txt", "api.github.com"),
            helper_check("allow.txt", "api.github.com"),
        ]
    );
    assert_eq!(entries(&list(run, "block.txt")), [".invalid"]);
    assert_eq!(list(run, "allow.txt"), allow_before);
    assert_eq!(
        fs::read_to_string(run.join(CHANGE_LOG))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[test]
fn allow_adds_a_new_domain_to_the_allowlist() {
    let dir = run_folder();
    let mut rt = fake();
    rt.exec_codes = [1, 0].into();
    let (code, out, err) = apply(&mut rt, dir.path(), Action::Allow, "docs.rs");
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(out.contains("allowed docs.rs"), "{out}");
    assert!(entries(&list(dir.path(), "allow.txt")).contains(&"docs.rs"));
}

#[test]
fn bad_input_changes_nothing() {
    let dir = run_folder();
    let before = list(dir.path(), "block.txt");
    let mut rt = fake();
    let (code, _, err) = apply(
        &mut rt,
        dir.path(),
        Action::Block,
        "evil.com\nhttp_access allow all",
    );
    assert_eq!(code, ExitCode::from(2));
    assert!(err.contains("is not a domain"), "{err}");
    assert_eq!(list(dir.path(), "block.txt"), before);
    assert_eq!(rt.calls, Vec::<Vec<String>>::new());
    assert!(!dir.path().join(CHANGE_LOG).exists());
}

#[test]
fn rules_lists_both_lists_without_the_placeholder() {
    let dir = run_folder();
    apply(&mut fake(), dir.path(), Action::Block, ".example.com");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(rules(dir.path(), &mut out, &mut err), ExitCode::SUCCESS);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("allow  api.github.com\n"), "{out}");
    assert!(out.ends_with("block  .example.com\n"), "{out}");
    assert!(!out.contains(".invalid"));
}

#[test]
fn parses_the_net_commands() {
    let p = |words: &[&str]| parse(words.iter().map(OsString::from).collect());
    let watch = |follow, json| Command::NetWatch {
        id: "t1".to_owned(),
        follow,
        json,
    };
    assert_eq!(p(&["net", "t1"]), Ok(watch(None, false)));
    assert_eq!(
        p(&["net", "t1", "--follow", "--json"]),
        Ok(watch(Some(true), true))
    );
    assert_eq!(p(&["net", "t1", "-f"]), Ok(watch(Some(true), false)));
    assert_eq!(
        p(&["net", "t1", "--no-follow"]),
        Ok(watch(Some(false), false))
    );
    assert_eq!(
        p(&["net", "t1", "block", "api.github.com"]),
        Ok(Command::NetChange {
            id: "t1".to_owned(),
            action: Action::Block,
            domain: "api.github.com".to_owned()
        })
    );
    assert!(matches!(
        p(&["net", "t1", "allow", ".x.org"]),
        Ok(Command::NetChange {
            action: Action::Allow,
            ..
        })
    ));
    assert_eq!(
        p(&["net", "t1", "rules"]),
        Ok(Command::NetRules {
            id: "t1".to_owned()
        })
    );
    // The hidden helpers still win.
    assert!(matches!(p(&["net", "up", "t1"]), Ok(Command::NetUp { .. })));
    assert!(matches!(
        p(&["net", "down", "t1"]),
        Ok(Command::NetDown { .. })
    ));
    for bad in [
        &["net", "t1", "block"][..],
        &["net", "t1", "--tail"],
        &["net", "t1", "block", "a", "b"],
        &["net"],
    ] {
        assert!(p(bad).is_err(), "{bad:?}");
    }
}
