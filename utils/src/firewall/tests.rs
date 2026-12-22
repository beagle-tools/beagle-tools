//! Tests for the firewall check, over canned `socketfilterfw` output
//! (never this machine's).
#![allow(clippy::panic)] // panicking is the correct failure mode in tests

use std::fmt::Write as _;
use std::path::Path;

use super::*;

const ON: &str = "Firewall is enabled. (State = 1)\n";
const OFF: &str = "Firewall is disabled. (State = 0)\n";
const NEW: &str = "/opt/homebrew/Cellar/beagle/0.37.0/bin/beagle";

/// `--listapps` output for `(path, allowed)` entries.
fn listapps(apps: &[(&str, bool)]) -> String {
    let mut out = format!("Total number of apps = {} \n", apps.len());
    for (i, (path, allow)) in apps.iter().enumerate() {
        let what = if *allow { "Allow" } else { "Block" };
        let _ = write!(
            out,
            "{} : {path} \n             ({what} incoming connections) \n",
            i + 1
        );
    }
    out
}

fn check(state: &str, apps: &[(&str, bool)], exists: bool) -> Vec<Problem> {
    problems(Some(state), Some(&listapps(apps)), Path::new(NEW), &|_| {
        exists
    })
}

#[test]
fn reads_the_global_state() {
    assert_eq!(enabled(ON), Some(true));
    assert_eq!(enabled(OFF), Some(false));
    assert_eq!(enabled("Firewall is blocking all non-essential"), None);
}

#[test]
fn reads_each_entry_and_whether_it_is_allowed() {
    let text = listapps(&[(NEW, true), ("/Applications/Zoom.app", false)]);
    assert_eq!(
        entries(&text),
        [
            (PathBuf::from(NEW), true),
            (PathBuf::from("/Applications/Zoom.app"), false)
        ]
    );
}

#[test]
fn an_allowed_binary_is_fine() {
    assert_eq!(check(ON, &[(NEW, true)], true), []);
}

#[test]
fn a_binary_with_no_entry_is_not_allowed_yet_and_the_fix_is_the_prompt() {
    let found = check(ON, &[("/Applications/Zoom.app", true)], true);
    let [Problem::Blocks(text)] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert!(
        text.contains("hasn't allowed this beagle version"),
        "{text}"
    );
    assert!(text.contains(NEW), "{text}");
    assert!(text.contains("run `beagle serve install` in a terminal and click Allow"));
    assert!(!text.contains("sudo"), "MDM refuses --add: {text}");
}

#[test]
fn a_blocked_binary_says_where_to_allow_it() {
    let found = check(ON, &[(NEW, false)], true);
    let [Problem::Blocks(text)] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert!(text.contains("blocks incoming connections"), "{text}");
}

#[test]
fn old_versions_that_are_gone_are_stale() {
    let old = "/opt/homebrew/Cellar/beagle/0.35.0/bin/beagle";
    let older = "/opt/homebrew/Cellar/beagle/0.32.0/bin/beagle";
    let found = check(ON, &[(NEW, true), (old, true), (older, true)], false);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(&found[0], Problem::Stale(t) if t.contains("lists 2 beagle versions")));
    // Ones still on disk (another checkout's build) are not stale.
    assert_eq!(check(ON, &[(NEW, true), (old, true)], true), []);
}

#[test]
fn a_firewall_that_is_off_or_unreadable_is_no_problem() {
    assert_eq!(check(OFF, &[], true), []);
    assert_eq!(problems(None, None, Path::new(NEW), &|_| true), []);
    assert_eq!(problems(Some(ON), None, Path::new(NEW), &|_| true), []);
}

#[cfg(unix)]
#[test]
fn the_probe_asks_socketfilterfw_about_the_resolved_binary() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let real = dir.path().join("beagle-real");
    std::fs::write(&real, "").unwrap_or_else(|e| panic!("{e}"));
    let link = dir.path().join("beagle");
    std::os::unix::fs::symlink(&real, &link).unwrap_or_else(|e| panic!("{e}"));
    let real = std::fs::canonicalize(&real).unwrap_or_else(|e| panic!("{e}"));
    let old = dir.path().join("Cellar/0.1.0/bin/beagle");
    let apps = listapps(&[
        (&real.to_string_lossy(), false),
        (&old.to_string_lossy(), true),
    ]);
    let run = |arg: &str| match arg {
        "--getglobalstate" => Some(ON.to_owned()),
        "--listapps" => Some(apps.clone()),
        other => panic!("unexpected probe {other}"),
    };
    let found = probe(&run, &link);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[1]
            .text()
            .contains("1 beagle version that no longer exist"),
        "{found:?}"
    );
    assert!(
        found[0].text().contains("blocks incoming connections"),
        "{found:?}"
    );
    assert!(found[0].text().contains(&*real.to_string_lossy()));
    // A binary that can't be resolved is looked up as given.
    let gone = dir.path().join("gone");
    let found = probe(&|_| Some(ON.to_owned()), &gone);
    assert!(
        found[0].text().contains(&*gone.to_string_lossy()),
        "{found:?}"
    );
}

#[test]
fn a_stale_problem_reads_as_its_text() {
    assert_eq!(Problem::Stale("old builds".into()).text(), "old builds");
}

#[test]
fn listapps_lines_that_are_not_entries_are_skipped() {
    let out = format!("ALF : on\n1 : {NEW}\n  (code signed)\n  (Allow incoming connections)\n");
    assert_eq!(entries(&out), [(std::path::PathBuf::from(NEW), true)]);
}
