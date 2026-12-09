//! The `stopped` and `not_ready` pushes, written through the fake host's
//! spool (`rig.rs`): never the real one, and serve is never really stopped.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::time::{Duration, Instant};

use beagle_serve::push::server_mode::{NOT_READY, STOPPED, TOOL};

use super::rig::Rig;
use crate::host::Svc;

#[test]
fn off_writes_stopped_before_it_stops_serve() {
    let rig = Rig::new();
    rig.run(&["on", "-t", "2"]).unwrap();
    rig.ctx
        .state
        .write("since", crate::session::now() - 3900)
        .unwrap();
    rig.run(&["off"]).unwrap();
    assert_eq!(rig.host.called().last().unwrap(), "serve stop");
    let spooled = rig.host.spooled.borrow();
    assert_eq!(spooled.len(), 1, "on was ready, so only stopped");
    let (r, serve) = &spooled[0];
    assert_eq!(*serve, Svc::Running, "written before serve stopped");
    assert_eq!((r.tool.as_str(), r.kind.as_str()), (TOOL, STOPPED));
    assert_eq!(r.title, "Server mode · stopped");
    assert_eq!(r.body, "Ran for 1h05m — the Mac can sleep again");
}

#[test]
fn off_gives_serve_push_wait_to_send_it() {
    let mut rig = Rig::new();
    rig.ctx.push_wait = Duration::from_millis(400);
    rig.run(&["on", "-t", "2"]).unwrap();
    let start = Instant::now();
    rig.run(&["off"]).unwrap();
    assert!(start.elapsed() >= Duration::from_millis(400));
}

#[test]
fn off_without_a_session_pushes_nothing() {
    let rig = Rig::new();
    let out = rig.run(&["off"]).unwrap();
    assert!(out.contains("already off"), "{out}");
    assert!(rig.host.spooled.borrow().is_empty());
}

#[test]
fn on_with_a_fail_line_pushes_not_ready_with_the_first_one() {
    let rig = Rig::new();
    rig.host.cert_days.set(-1);
    rig.host.healthy.set(false);
    let out = rig.run(&["on", "-t", "2"]).unwrap();
    assert!(out.contains("Not ready"), "{out}");
    let spooled = rig.host.spooled.borrow();
    assert_eq!(spooled.len(), 1);
    let r = &spooled[0].0;
    assert_eq!(r.kind, NOT_READY);
    assert_eq!(r.title, "Server mode · not ready");
    assert!(
        r.body.starts_with("beagle serve: running but"),
        "the first ✗ line: {}",
        r.body
    );
    drop(spooled);
    rig.run(&["off"]).unwrap();
}

#[test]
fn a_ready_on_pushes_nothing() {
    let rig = Rig::new();
    let out = rig.run(&["on", "-t", "2"]).unwrap();
    assert!(out.contains("Ready"), "{out}");
    assert!(rig.host.spooled.borrow().is_empty());
    rig.run(&["off"]).unwrap();
}
