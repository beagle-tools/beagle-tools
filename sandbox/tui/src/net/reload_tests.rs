//! Tests for getting a list edit into the proxy: the helper check, the
//! reconfigure kept for older proxies, squid.conf's use of the helper, and
//! the helper script itself. A fake runtime; never runs podman or squid.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::process::ExitCode;

use super::reload::HELPER;
use super::rules::{Action, CHANGE_LOG};
use super::rules_tests::{apply, fake, helper_check, run_folder};
use super::{squid_conf, LIST_ACL};

#[test]
fn net_up_writes_the_helper_and_squid_reads_the_lists_only_through_it() {
    let dir = run_folder();
    assert_eq!(
        fs::read_to_string(dir.path().join("net").join(HELPER)).unwrap(),
        LIST_ACL
    );
    let conf = squid_conf("t1");
    assert!(!conf.contains("dstdomain"), "{conf}");
    for (list, unreadable) in [("allow.txt", "ERR"), ("block.txt", "OK")] {
        let line =
            format!("/bin/sh /etc/squid/beagle/{HELPER} /etc/squid/beagle/{list} {unreadable}\n");
        assert!(conf.contains(&line), "{list}: {conf}");
    }
    assert!(conf.contains("acl allowed external allow_list\n"));
    assert!(conf.contains("acl blocked external block_list\n"));
    // Cached results would keep a block from applying.
    assert_eq!(conf.matches("ttl=0 negative_ttl=0").count(), 2);
}

#[test]
fn a_change_the_proxy_does_not_see_is_an_error_and_logged_as_not_applied() {
    for (codes, action, says) in [
        (vec![125], Action::Block, "isn't running"),
        (vec![2], Action::Block, "can't read block.txt"),
        (vec![1], Action::Block, "doesn't see the new list"),
        (vec![0], Action::Allow, "doesn't see the new list"),
        (vec![1, 1], Action::Allow, "doesn't see the new list"),
    ] {
        let dir = run_folder();
        let mut rt = fake();
        rt.exec_codes = codes.clone().into();
        let (code, _, err) = apply(&mut rt, dir.path(), action, "example.com");
        assert_eq!(code, ExitCode::FAILURE, "{codes:?}");
        assert!(err.contains(says), "{codes:?} {says}: {err}");
        assert!(err.contains("example.com in the list"), "{err}");
        let log = fs::read_to_string(dir.path().join(CHANGE_LOG)).unwrap();
        assert!(log.contains("\"applied\":false"), "{log}");
    }
}

#[test]
fn a_domain_rule_is_checked_by_its_bare_name() {
    let dir = run_folder();
    let mut rt = fake();
    let (code, _, err) = apply(&mut rt, dir.path(), Action::Block, ".example.com");
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(rt.calls, [helper_check("block.txt", "example.com")]);
}

/// A run folder from before the helper: its proxy reads the lists with
/// `dstdomain`, so it still needs a reconfigure.
fn old_run_folder() -> tempfile::TempDir {
    let dir = run_folder();
    fs::remove_file(dir.path().join("net").join(HELPER)).unwrap();
    dir
}

#[test]
fn a_proxy_from_before_the_helper_is_still_reconfigured() {
    let dir = old_run_folder();
    let mut rt = fake();
    let (code, out, err) = apply(&mut rt, dir.path(), Action::Block, "example.com");
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert!(out.contains("blocked example.com; squid reloaded"), "{out}");
    assert_eq!(
        rt.calls,
        [
            vec!["logs", "sbx-t1-squid"],
            vec!["exec", "sbx-t1-squid", "squid", "-k", "reconfigure"],
            vec!["logs", "sbx-t1-squid"],
        ]
    );
}

#[test]
fn a_failed_or_fail_open_reload_is_an_error_and_logged_as_not_applied() {
    for (logs_code, exec_code, fail_open, says) in [
        (125, 0, false, "isn't running"),
        (0, 1, false, "reconfigure` failed"),
        (0, 0, true, "may block nothing"),
    ] {
        let dir = old_run_folder();
        let mut rt = fake();
        rt.logs_code = logs_code;
        rt.exec_code = exec_code;
        rt.fail_open = fail_open;
        let (code, _, err) = apply(&mut rt, dir.path(), Action::Block, "example.com");
        assert_eq!(code, ExitCode::FAILURE);
        assert!(err.contains(says), "{says}: {err}");
        assert!(err.contains("blocked example.com in the list"), "{err}");
        let log = fs::read_to_string(dir.path().join(CHANGE_LOG)).unwrap();
        assert!(log.contains("\"applied\":false"), "{log}");
    }
}

/// Runs the helper as squid does: hosts in, one answer per line out.
#[cfg(unix)]
fn helper(list: &std::path::Path, unreadable: &str, hosts: &str) -> String {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(HELPER);
    fs::write(&script, LIST_ACL).unwrap();
    let mut child = Command::new("/bin/sh")
        .arg(&script)
        .arg(list)
        .arg(unreadable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(hosts.as_bytes())
        .unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[cfg(unix)]
#[test]
fn the_helper_matches_like_dstdomain_rereads_the_list_and_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("allow.txt");
    fs::write(
        &list,
        "# c\n.invalid\napi.github.com\n.githubusercontent.com",
    )
    .unwrap();
    let hosts = "api.github.com\nAPI.GitHub.com\ngithub.com\nraw.githubusercontent.com\n\
                 githubusercontent.com\nevilgithubusercontent.com\nx.api.github.com\n";
    assert_eq!(
        helper(&list, "ERR", hosts),
        "OK\nOK\nERR\nOK\nOK\nERR\nERR\n"
    );
    // An edit applies to the next request: no reload.
    fs::write(&list, "github.com\n").unwrap();
    assert_eq!(
        helper(&list, "ERR", "github.com\napi.github.com\n"),
        "OK\nERR\n"
    );
    // Unreadable: the allowlist allows nothing, the blocklist blocks all.
    let gone = dir.path().join("gone.txt");
    assert_eq!(helper(&gone, "ERR", "github.com\n"), "ERR\n");
    assert_eq!(helper(&gone, "OK", "github.com\n"), "OK\n");
}
