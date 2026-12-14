//! `agent_core::daemon::status` reports only the daemon serving the state
//! dir in use. Its own test binary: it sets `AGENTD_STATE_DIR`, which no
//! other test in this process may race.

#![allow(clippy::unwrap_used)]

use agent_core::daemon::{status, DaemonStatus};

#[test]
fn only_the_heartbeat_in_this_state_dir_counts() {
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("mine");
    let other = dir.path().join("other");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::create_dir_all(&other).unwrap();

    // No heartbeat here: stopped, even if some other agentd is running on
    // this machine for its own state dir.
    std::env::set_var("AGENTD_STATE_DIR", &mine);
    assert_eq!(status(), DaemonStatus::Stopped { last: None });

    // A live, fresh beat (this test process stands in for the daemon).
    let beat = format!(
        "{} 5 {}\n",
        std::process::id(),
        chrono::Utc::now().timestamp()
    );
    std::fs::write(mine.join("agentd.heartbeat"), beat).unwrap();
    assert_eq!(status(), DaemonStatus::Running);

    // That daemon serves `mine`, not `other`.
    std::env::set_var("AGENTD_STATE_DIR", &other);
    assert_eq!(status(), DaemonStatus::Stopped { last: None });
}
