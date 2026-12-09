//! The `examples/baseline` project: its manifests load, and the agentd
//! upkeep scripts (watchdog, version check, doctor) behave.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use common::{baseline, Rig};

const JOBS: &[&str] = &[
    "agentd-watchdog",
    "branch-sweep",
    "daemon-version-check",
    "doctor-nightly",
    "worktree-vacuum",
];

#[test]
fn every_baseline_job_loads_with_a_schedule_and_a_purpose() {
    let out = agent_core::manifest::load_root(&baseline().join("..")).unwrap();
    let issues: Vec<_> = out
        .issues
        .iter()
        .filter(|i| i.path.components().any(|c| c.as_os_str() == "baseline"))
        .collect();
    assert!(issues.is_empty(), "{issues:?}");
    let mut names: Vec<&str> = out
        .agents
        .iter()
        .filter(|a| a.project == "baseline")
        .map(|a| {
            assert!(a.schedule.is_some(), "{} has no schedule", a.name);
            assert!(a.purpose.is_some(), "{} has no job-purpose.md", a.name);
            a.name.as_str()
        })
        .collect();
    names.sort_unstable();
    assert_eq!(names, JOBS);
}

/// agentd's `runs` table, as much of it as the watchdog reads.
fn store(path: &Path, runs: &[(&str, &str, &str)]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS runs (id TEXT PRIMARY KEY, project TEXT NOT NULL,
         agent TEXT NOT NULL, state TEXT NOT NULL, created_at TEXT NOT NULL);",
    )
    .unwrap();
    for (i, (job, state, at)) in runs.iter().enumerate() {
        let (project, agent) = job.split_once('/').unwrap();
        db.execute(
            "INSERT INTO runs VALUES (?1, ?2, ?3, ?4, ?5)",
            (format!("{job}-{at}-{i}"), project, agent, state, at),
        )
        .unwrap();
    }
}

#[test]
fn watchdog_announces_a_broken_job_once_and_its_recovery() {
    let mut rig = Rig::new();
    let db = rig.path().join("state/state.db");
    store(
        &db,
        &[
            ("acme/sync", "succeeded", "2026-01-01T00:00"),
            ("acme/sync", "timedout", "2026-01-01T01:00"),
            ("acme/sync", "failed", "2026-01-01T02:00"),
            ("acme/sync", "timedout", "2026-01-01T03:00"),
            // Two failures and a success since: not broken.
            ("acme/report", "failed", "2026-01-01T01:00"),
            ("acme/report", "failed", "2026-01-01T02:00"),
            ("acme/report", "succeeded", "2026-01-01T03:00"),
            // The watchdog itself never counts.
            ("baseline/agentd-watchdog", "failed", "2026-01-01T01:00"),
            ("baseline/agentd-watchdog", "failed", "2026-01-01T02:00"),
            ("baseline/agentd-watchdog", "failed", "2026-01-01T03:00"),
        ],
    );

    let first = rig.run("agentd-watchdog.sh", "agentd-watchdog");
    assert_eq!(first.code, Some(1), "{}{}", first.stdout, first.stderr);
    assert_eq!(
        first.notify.as_deref(),
        Some("failing their last 3 runs: acme/sync\n")
    );
    assert!(first.stderr.contains("ERROR agentd-watchdog: acme/sync"));

    let again = rig.run("agentd-watchdog.sh", "agentd-watchdog");
    assert!(again.ok, "{}", again.stderr);
    assert_eq!(again.notify, None, "announced twice");

    store(&db, &[("acme/sync", "succeeded", "2026-01-01T04:00")]);
    let healed = rig.run("agentd-watchdog.sh", "agentd-watchdog");
    assert!(healed.ok, "{}", healed.stderr);
    assert_eq!(healed.notify.as_deref(), Some("recovered: acme/sync\n"));
}

#[test]
fn watchdog_without_a_store_does_nothing() {
    let mut rig = Rig::new();
    let out = rig.run("agentd-watchdog.sh", "agentd-watchdog");
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(out.notify, None);
}

/// A fake `beagle` whose `doctor` prints `$DOCTOR_OUT`.
fn doctor_rig() -> Rig {
    let rig = Rig::new();
    rig.fake(
        "beagle",
        "#!/bin/sh\n[ \"$1\" = doctor ] && cat \"$DOCTOR_OUT\"\n",
    );
    rig
}

fn doctor_says(rig: &Rig, text: &str) {
    std::fs::write(rig.path().join("doctor.out"), text).unwrap();
}

#[test]
fn doctor_announces_only_changes() {
    let mut rig = doctor_rig();
    let out = rig.path().join("doctor.out");
    rig.set("DOCTOR_OUT", out.display().to_string());
    rig.set(
        "AGENTD_CTL",
        format!("{} agent", rig.path().join("bin/beagle").display()),
    );

    doctor_says(&rig, "✓ gh is signed in\n⚠ tmux is old\n");
    let first = rig.run("doctor-nightly.sh", "doctor-nightly");
    assert!(first.ok, "{}", first.stderr);
    assert_eq!(
        first.notify.as_deref(),
        Some("doctor: 1 new problem(s): ⚠ tmux is old\n")
    );
    assert!(std::fs::read_to_string(first.data.join("doctor.txt"))
        .unwrap()
        .contains("✓ gh"));

    let same = rig.run("doctor-nightly.sh", "doctor-nightly");
    assert_eq!(same.notify, None, "the same problem announced again");

    doctor_says(
        &rig,
        "⚠ tmux is old\n✗ skills are stale, run 'beagle setup'\n",
    );
    let worse = rig.run("doctor-nightly.sh", "doctor-nightly");
    assert_eq!(
        worse.notify.as_deref(),
        Some("doctor: 1 new problem(s): ✗ skills are stale, run 'beagle setup'\n")
    );

    doctor_says(&rig, "✓ all good\n");
    let clear = rig.run("doctor-nightly.sh", "doctor-nightly");
    assert_eq!(clear.notify.as_deref(), Some("doctor: all clear\n"));
}

/// A fake daemon binary whose `daemon restart` is recorded, a live process
/// as the daemon, and its heartbeat.
fn version_rig() -> (Rig, std::process::Child) {
    let mut rig = Rig::new();
    let log = rig.path().join("restarts");
    rig.fake(
        "beagle",
        &format!(
            "#!/bin/sh\ncase \"$*\" in\n  --version) echo 'beagle 9.9.9' ;;\n  'agent daemon restart') echo restart >> '{}' ;;\nesac\n",
            log.display()
        ),
    );
    let daemon = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let state = rig.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("agentd.heartbeat"),
        format!("{} 5 0\n", daemon.id()),
    )
    .unwrap();
    rig.set(
        "AGENTD_CTL",
        format!("{} agent", rig.path().join("bin/beagle").display()),
    );
    (rig, daemon)
}

/// Moves `path`'s mtime an hour into the future (`later`) or the past.
fn set_mtime(path: &Path, later: bool) {
    let now = std::time::SystemTime::now();
    let hour = std::time::Duration::from_secs(3600);
    let when = if later { now + hour } else { now - hour };
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn version_check_restarts_a_daemon_older_than_its_binary() {
    let (mut rig, mut daemon) = version_rig();
    // Installed after the daemon started (past the minute of slack).
    set_mtime(&rig.path().join("bin/beagle"), true);
    let out = rig.run("daemon-version-check.sh", "daemon-version-check");
    daemon.kill().unwrap();
    assert!(out.ok, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.notify.as_deref(),
        Some("restarted agentd onto beagle 9.9.9\n")
    );
    assert_eq!(
        std::fs::read_to_string(rig.path().join("restarts")).unwrap(),
        "restart\n"
    );
}

#[test]
fn version_check_leaves_a_current_daemon_alone() {
    let (mut rig, mut daemon) = version_rig();
    set_mtime(&rig.path().join("bin/beagle"), false);
    let out = rig.run("daemon-version-check.sh", "daemon-version-check");
    daemon.kill().unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(out.notify, None);
    assert!(!rig.path().join("restarts").exists());
}

#[test]
fn version_check_only_reports_when_auto_restart_is_off() {
    let (mut rig, mut daemon) = version_rig();
    rig.set("DAEMON_AUTO_RESTART", "0");
    set_mtime(&rig.path().join("bin/beagle"), true);
    let out = rig.run("daemon-version-check.sh", "daemon-version-check");
    daemon.kill().unwrap();
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("daemon restart"), "{}", out.stderr);
    assert!(!rig.path().join("restarts").exists());
}
