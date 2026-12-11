//! `extend`: a timed session's end moves later without stopping it, over
//! the fake rig (fake `caffeinate`, temp state, fake host).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::rig::{eventually, pid, Rig};
use crate::cli::{parse, Cmd};
use crate::extend::Extend;
use crate::host::Host as _;
use crate::procs::{alive, Target};
use crate::session::now;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn extend_takes_one_positive_number_of_hours() {
    assert_eq!(
        parse(&words(&["extend", "2"])),
        Ok(Cmd::Extend {
            hours: "2".into(),
            secs: 7200
        })
    );
    assert_eq!(
        parse(&words(&["extend", "0.5"])),
        Ok(Cmd::Extend {
            hours: "0.5".into(),
            secs: 1800
        })
    );
    assert_eq!(parse(&words(&["extend", "--help"])), Ok(Cmd::Help));
    for bad in [
        &["extend"][..],
        &["extend", "0"],
        &["extend", "-1"],
        &["extend", "x"],
    ] {
        assert!(parse(&words(bad)).is_err(), "{bad:?}");
    }
    assert!(parse(&words(&["extend", "1", "2"]))
        .unwrap_err()
        .contains("unexpected argument: 2"));
}

#[test]
fn extend_moves_the_end_and_swaps_caffeinate_and_the_timer() {
    let rig = Rig::new();
    rig.run(&["on", "-t", "2", "--no-lock"]).unwrap();
    let state = &rig.ctx.state;
    let progs = &rig.ctx.progs;
    let (caf, timer) = (pid(state, "caffeinate.pid"), pid(state, "timer.pid"));
    let until = state.read_i64("until").unwrap();
    let since = state.read("since");

    let out = rig.run(&["extend", "1"]).unwrap();
    assert!(
        out.starts_with("server mode extended by 1h — ends in 2h59m")
            || out.starts_with("server mode extended by 1h — ends in 3h00m"),
        "{out}"
    );
    assert_eq!(state.read_i64("until"), Some(until + 3600));
    assert_eq!(state.read("since"), since, "the session is the same one");
    let (new_caf, new_timer) = (pid(state, "caffeinate.pid"), pid(state, "timer.pid"));
    assert_ne!(new_caf, caf);
    assert_ne!(new_timer, timer);
    assert!(alive(progs, Target::Pid(new_caf)));
    assert!(alive(progs, Target::Pid(new_timer)));
    assert!(eventually(5, || !alive(progs, Target::Pid(caf))));
    assert!(eventually(5, || !alive(progs, Target::Pid(timer))));
    // The new backstop ends at the new end (3h, less a second or so).
    assert!(eventually(5, || rig
        .calls()
        .lines()
        .filter(|l| l.starts_with("caffeinate -i -s -t "))
        .any(|l| ["10800", "10799", "10798"]
            .iter()
            .any(|s| l.ends_with(s)))));
    // serve was neither stopped nor restarted; still on.
    assert!(!rig.host.called().contains(&"serve stop".into()));
    let status = rig.run(&["status"]).unwrap();
    assert!(
        status.contains("ends in 2h59m") || status.contains("ends in 3h00m"),
        "{status}"
    );
    rig.run(&["off"]).unwrap();
    assert!(eventually(5, || !alive(progs, Target::Pid(new_caf))));
}

#[test]
fn extend_after_the_end_counts_from_now() {
    let rig = Rig::new();
    rig.run(&["on", "-t", "1", "--no-lock"]).unwrap();
    // The timer missed its moment (the Mac slept through it, say).
    rig.ctx.state.write("until", now() - 600).unwrap();
    let until = rig.ctx.extend_session(1800).unwrap();
    assert!((now() + 1799..=now() + 1800).contains(&until), "{until}");
    rig.run(&["off"]).unwrap();
}

#[test]
fn extend_refuses_when_off_or_without_a_timer() {
    let rig = Rig::new();
    assert_eq!(
        rig.run(&["extend", "1"]).unwrap_err(),
        "server mode is off — nothing to extend"
    );
    rig.run(&["on", "--no-lock"]).unwrap();
    // An older beagle's session without -t: no end time.
    std::fs::remove_file(rig.ctx.state.path("until")).unwrap();
    let caf = pid(&rig.ctx.state, "caffeinate.pid");
    let Err(Extend::Refused(why)) = rig.ctx.extend_session(3600) else {
        panic!("a session without an end was extended");
    };
    assert!(
        why.contains("no end time (started by an older beagle)"),
        "{why}"
    );
    // Nothing changed.
    assert_eq!(pid(&rig.ctx.state, "caffeinate.pid"), caf);
    assert_eq!(rig.ctx.state.read("until"), None);
    rig.run(&["off"]).unwrap();
}

#[test]
fn extend_refuses_an_end_more_than_a_day_away() {
    let rig = Rig::new();
    rig.run(&["on", "-t", "20", "--no-lock"]).unwrap();
    let until = rig.ctx.state.read_i64("until");
    let caf = pid(&rig.ctx.state, "caffeinate.pid");
    let err = rig.run(&["extend", "5"]).unwrap_err();
    assert!(
        err.contains("server mode ends at most 24h from now"),
        "{err}"
    );
    assert!(
        err.contains("extended by at most 3h59m") || err.contains("at most 4h00m"),
        "{err}"
    );
    // Nothing changed.
    assert_eq!(rig.ctx.state.read_i64("until"), until);
    assert_eq!(pid(&rig.ctx.state, "caffeinate.pid"), caf);
    // Up to the cap is fine.
    rig.run(&["extend", "3.9"]).unwrap();
    rig.run(&["off"]).unwrap();
}

#[test]
fn extend_keeps_lid_sleep_disabled() {
    let rig = Rig::new();
    rig.run(&["on", "-t", "1", "--lid", "--no-lock"]).unwrap();
    let caf = pid(&rig.ctx.state, "caffeinate.pid");
    rig.run(&["extend", "1"]).unwrap();
    assert!(eventually(5, || !alive(&rig.ctx.progs, Target::Pid(caf))));
    // The watchdog follows caffeinate.pid to the new caffeinate.
    assert_eq!(rig.host.sleep_disabled(), Some(true));
    let out = rig.run(&["off"]).unwrap();
    assert!(out.contains("lid sleep restored"), "{out}");
}

#[test]
fn extend_refuses_a_lid_session_whose_watchdog_predates_it() {
    let rig = Rig::new();
    rig.run(&["on", "-t", "1", "--lid", "--no-lock"]).unwrap();
    // What `on --lid` wrote before the watchdog followed the pid file.
    rig.ctx.state.write("lid", 1).unwrap();
    let until = rig.ctx.state.read_i64("until");
    let err = rig.run(&["extend", "1"]).unwrap_err();
    assert!(
        err.contains("extending would turn lid sleep back on"),
        "{err}"
    );
    assert_eq!(rig.ctx.state.read_i64("until"), until);
    rig.run(&["off"]).unwrap();
}
