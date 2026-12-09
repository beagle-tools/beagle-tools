//! `--lid`: lid sleep off only while server mode runs, and always back on
//! afterwards. A fake host stands in for sudo and pmset; the watchdog
//! script runs for real against a fake `pmset`, without sudo.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::fs;
use std::process::Command;

use super::rig::{eventually, pid, script, Rig};
use crate::cli::{parse, Cmd};
use crate::config;
use crate::lid::{leftover, parse_sleep_disabled, WATCHDOG};
use crate::procs::{spawn_detached, stop, Programs, Target};
use crate::state::StateDir;

#[test]
fn lid_comes_from_the_flag_then_the_file_then_off() {
    let opts =
        |args: &[&str]| match parse(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()) {
            Ok(Cmd::On(o)) => o,
            other => panic!("{other:?}"),
        };
    let file = config::parse("lid = true").unwrap();
    let none = config::Config::default();
    assert!(!config::plan(&opts(&["on"]), &none).unwrap().lid);
    assert!(config::plan(&opts(&["on"]), &file).unwrap().lid);
    assert!(config::plan(&opts(&["on", "--lid"]), &none).unwrap().lid);
    assert!(!config::plan(&opts(&["on", "--no-lid"]), &file).unwrap().lid);
    assert!(parse(&["on".into(), "--lid=1".into()]).is_err());
}

#[test]
fn pmset_output_says_whether_lid_sleep_is_disabled() {
    let g = "System-wide power settings:\n SleepDisabled\t\t1\nCurrently in use:\n standby              1\n";
    assert_eq!(parse_sleep_disabled(g), Some(true));
    assert_eq!(
        parse_sleep_disabled(&g.replace("Disabled\t\t1", "Disabled\t\t0")),
        Some(false)
    );
    assert_eq!(parse_sleep_disabled(" standby 1\n"), None);
}

#[test]
fn a_leftover_is_only_a_problem_while_server_mode_is_off() {
    assert!(leftover(Some(true), false)
        .unwrap()
        .contains("sudo pmset -a disablesleep 0"));
    assert_eq!(leftover(Some(true), true), None);
    assert_eq!(leftover(Some(false), false), None);
    assert_eq!(leftover(None, false), None);
}

#[test]
fn the_watchdog_restores_lid_sleep_when_the_session_ends() {
    // The real script, as the user (no sudo), against a fake pmset.
    let tmp = tempfile::tempdir().unwrap();
    let rec = tmp.path().join("pmset.calls");
    let pmset = script(
        &tmp.path().join("pmset"),
        &format!("echo \"$*\" >> '{}'", rec.display()),
    );
    let state = StateDir::new(tmp.path().join("state"));
    let session = spawn_detached(Command::new("sleep").arg("30")).unwrap();
    state.write("caffeinate.pid", session).unwrap();
    let status = Command::new("sh")
        .args(["-c", WATCHDOG, "_"])
        .arg(&pmset)
        .arg(state.path("caffeinate.pid"))
        .arg("0.1")
        .status()
        .unwrap();
    assert!(status.success());
    let calls = || fs::read_to_string(&rec).unwrap_or_default();
    assert_eq!(calls(), "-a disablesleep 1\n");
    // `extend` swaps in a new caffeinate: the watchdog follows the file.
    let next = spawn_detached(Command::new("sleep").arg("30")).unwrap();
    state.write("caffeinate.pid", next).unwrap();
    stop(&Programs::system(), Target::Pid(session));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(calls(), "-a disablesleep 1\n");
    stop(&Programs::system(), Target::Pid(next));
    assert!(eventually(5, || calls() == "-a disablesleep 1\n-a disablesleep 0\n"));
}

#[test]
fn the_watchdog_restores_lid_sleep_when_the_pid_file_goes_or_is_junk() {
    for junk in [None, Some(""), Some("1"), Some("-1"), Some("12 34")] {
        let tmp = tempfile::tempdir().unwrap();
        let rec = tmp.path().join("pmset.calls");
        let pmset = script(
            &tmp.path().join("pmset"),
            &format!("echo \"$*\" >> '{}'", rec.display()),
        );
        let file = tmp.path().join("caffeinate.pid");
        if let Some(text) = junk {
            fs::write(&file, text).unwrap();
        }
        let status = Command::new("sh")
            .args(["-c", WATCHDOG, "_"])
            .arg(&pmset)
            .arg(&file)
            .arg("0.1")
            .status()
            .unwrap();
        assert!(status.success());
        let calls = || fs::read_to_string(&rec).unwrap_or_default();
        assert!(
            eventually(5, || calls() == "-a disablesleep 1\n-a disablesleep 0\n"),
            "{junk:?}: {}",
            calls()
        );
    }
}

#[test]
fn the_watchdog_does_nothing_more_when_pmset_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let pmset = script(&tmp.path().join("pmset"), "exit 1");
    let status = Command::new("sh")
        .args(["-c", WATCHDOG, "_"])
        .arg(&pmset)
        .args(["1", "0.1"])
        .status()
        .unwrap();
    assert!(!status.success());
}

#[test]
fn lid_on_then_off_restores_lid_sleep() {
    let rig = Rig::new();
    let out = rig.run(&["on", "--lid", "--no-lock"]).unwrap();
    assert!(out.contains("sudo pmset -a disablesleep 1"), "{out}");
    assert!(out.contains("✓ lid: awake with the lid closed"), "{out}");
    assert_eq!(rig.ctx.state.read("lid"), Some("follows".into()));
    // The watchdog watches this session's caffeinate.pid.
    assert_eq!(
        rig.host.watchdog.borrow().clone(),
        Some(rig.ctx.state.path("caffeinate.pid"))
    );
    assert!(pid(&rig.ctx.state, "caffeinate.pid") > 0);
    assert!(rig
        .run(&["status"])
        .unwrap()
        .contains("✓ lid: awake with the lid closed"));

    let out = rig.run(&["off"]).unwrap();
    assert!(out.contains("lid sleep restored"), "{out}");
    assert_eq!(rig.host.sleep_disabled.get(), Some(false));
    // The watchdog did it: no second sudo.
    assert!(!rig
        .host
        .called()
        .iter()
        .any(|c| c.starts_with("lid restore")));
}

#[test]
fn off_restores_it_itself_when_the_watchdog_did_not() {
    let rig = Rig::new();
    rig.run(&["on", "--lid", "--no-lock"]).unwrap();
    rig.host.watchdog.replace(None); // it died with the Mac's sleep, say
    rig.host.sudo_cached.set(true);
    let out = rig.run(&["off"]).unwrap();
    assert!(out.contains("✓ lid sleep restored"), "{out}");
    assert!(rig.host.called().contains(&"lid restore (sudo -n)".into()));
}

#[test]
fn off_without_sudo_says_loudly_how_to_fix_it() {
    let rig = Rig::new();
    rig.run(&["on", "--lid", "--no-lock"]).unwrap();
    rig.host.watchdog.replace(None);
    rig.host.sudo_ok.set(false);
    let out = rig.run(&["off"]).unwrap();
    assert!(
        out.contains("✗ lid sleep is still disabled — run `sudo pmset -a disablesleep 0`"),
        "{out}"
    );
}

#[test]
fn a_refused_sudo_carries_on_without_lid() {
    let rig = Rig::new();
    rig.host.sudo_ok.set(false);
    let out = rig.run(&["on", "--lid", "--no-lock"]).unwrap();
    assert!(
        out.contains("⚠ lid: couldn't disable lid sleep (sudo: a password is required) — carrying on without --lid"),
        "{out}"
    );
    assert!(out.contains("Ready — open Beagle on your phone"), "{out}");
    assert_eq!(rig.ctx.state.read("lid"), None);
    assert_eq!(rig.host.sleep_disabled.get(), Some(false));
    rig.run(&["off"]).unwrap();
}

#[test]
fn lid_on_battery_warns() {
    let rig = Rig::new();
    rig.config("lid = true");
    rig.host.battery.set(true);
    let out = rig.run(&["on", "--no-lock"]).unwrap();
    assert!(
        out.contains("⚠ lid: awake with the lid closed, on battery"),
        "{out}"
    );
    rig.run(&["off"]).unwrap();
}

#[test]
fn a_leftover_after_a_reboot_is_flagged_and_fixed_on_request() {
    let rig = Rig::new();
    rig.host.sleep_disabled.set(Some(true));
    assert!(rig.ctx.lid_warning().is_some());
    rig.host.tty.set(true);
    let out = rig.run(&["status"]).unwrap();
    assert!(
        out.starts_with("server mode: off\n  ⚠ lid sleep is disabled"),
        "{out}"
    );
    assert!(out.contains("[Y/n]"), "{out}");
    assert!(out.contains("✓ lid sleep restored"), "{out}");
    assert_eq!(
        rig.host.called(),
        ["lid restore (sudo -n)", "ask", "lid restore (sudo)"]
    );
    assert!(rig.ctx.lid_warning().is_none());
}

#[test]
fn a_leftover_without_a_terminal_is_reported_not_prompted() {
    let rig = Rig::new();
    rig.host.sleep_disabled.set(Some(true));
    let out = rig.run(&["status"]).unwrap();
    assert!(out.contains("✗ lid sleep is still disabled"), "{out}");
    assert!(!rig.host.called().contains(&"ask".into()));
    // Declined at the prompt: still said, still not fixed.
    rig.host.tty.set(true);
    rig.host.yes.set(false);
    let out = rig.run(&["status"]).unwrap();
    assert!(out.contains("✗ lid sleep is still disabled"), "{out}");
    assert_eq!(rig.host.sleep_disabled.get(), Some(true));
}

#[test]
fn on_without_lid_fixes_a_leftover_first() {
    let rig = Rig::new();
    rig.host.sleep_disabled.set(Some(true));
    rig.host.sudo_cached.set(true);
    let out = rig.run(&["on", "--no-lock"]).unwrap();
    assert!(out.contains("✓ lid sleep restored"), "{out}");
    assert_eq!(rig.host.sleep_disabled.get(), Some(false));
    rig.run(&["off"]).unwrap();
}
