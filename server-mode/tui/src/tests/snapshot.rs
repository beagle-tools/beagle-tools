//! What `beagle serve` reports at `GET /v1/server-mode`, read from the
//! state files a session on the fake host leaves.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use beagle_serve::api::server_mode::ServerMode;

use super::rig::{script, Rig};
use crate::report::Line;
use crate::snapshot::{read_checks, save_checks};

#[test]
fn off_is_the_default() {
    let rig = Rig::new();
    assert_eq!(rig.ctx.snapshot(), ServerMode::default());
}

#[test]
fn a_session_reports_its_times_file_and_checklist_until_off() {
    let rig = Rig::new();
    rig.host.exposure.borrow_mut().push("port 22 open".into());
    let file = script(&rig.tmp.path().join("run.sh"), "sleep 30");
    rig.run(&["on", "-t", "2", "--no-lock", "-f", file.to_str().unwrap()])
        .unwrap();

    let mode = rig.ctx.snapshot();
    assert!(mode.on);
    let since = mode.since.unwrap();
    assert_eq!(mode.until, Some(since + 7200));
    assert!(!mode.lid);
    let startup = mode.startup.unwrap();
    assert_eq!(startup.file, "run.sh", "the file name, never its path");
    assert!(startup.running);
    let checks = mode.checks.unwrap();
    assert!(checks.ok >= 2, "{checks:?}");
    assert_eq!(checks.warnings, ["exposure: port 22 open"]);
    assert_eq!(checks.failures, Vec::<String>::new());

    let json = rig.ctx.snapshot().to_json(since + 600);
    assert_eq!(json["seconds_left"], 6600);
    assert_eq!(json["startup"]["file"], "run.sh");

    // `status` refreshes the checklist.
    rig.host.exposure.borrow_mut().clear();
    rig.run(&["status"]).unwrap();
    assert_eq!(
        rig.ctx.snapshot().checks.unwrap().warnings,
        Vec::<String>::new()
    );

    rig.run(&["off"]).unwrap();
    assert_eq!(rig.ctx.snapshot(), ServerMode::default());
    assert_eq!(rig.ctx.state.read("checks"), None, "off clears it");
}

#[test]
fn the_checks_file_round_trips() {
    let rig = Rig::new();
    let dir = &rig.ctx.state;
    assert_eq!(read_checks(dir), None);
    save_checks(
        dir,
        &[
            Line::ok("agentd: running"),
            Line::warn("certificate: 9 days left"),
            Line::fail("beagle serve: stopped\nsecond line"),
        ],
    );
    let checks = read_checks(dir).unwrap();
    assert!(checks.checked_at > 0);
    assert_eq!(checks.ok, 1);
    assert_eq!(checks.warnings, ["certificate: 9 days left"]);
    assert_eq!(checks.failures, ["beagle serve: stopped second line"]);
}
