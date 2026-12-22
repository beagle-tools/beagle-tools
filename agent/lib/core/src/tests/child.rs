//! Runs one test again in a child copy of the test binary with its own
//! environment, for the thin functions that read process-wide variables
//! (`HOME`, `AGENTD_*`, `XDG_*`, `BEAGLE_EVENTS`): setting those in-process
//! would race every other test running at the same time.
//!
//! ```text
//! #[test] fn t() {
//!     if !enter(module_path!(), "t", &[("HOME", Some(dir))]) { return; } // parent: ran the child
//!     …                                                                 // child: the real test
//! }
//! ```

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::ffi::OsStr;
use std::process::Command;

/// Set in the child, so the test knows to run its body.
const MARK: &str = "AGENT_CORE_TEST_CHILD";

/// Every variable the crate reads, cleared in the child unless a test sets
/// it: the developer's own values must never leak into a test.
const CLEARED: [&str; 9] = [
    "HOME",
    "AGENTD_STATE_DIR",
    "AGENTD_MANIFESTS_DIR",
    "AGENTD_CONFIG_DIR",
    "AGENTD_PROTECTED_ORGS",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
    "BEAGLE_EVENTS",
    "BEAGLE_EVENTS_DIR",
];

/// In the child: `true`, run the test body. In the parent: re-runs the test
/// `name` of `module` in a child with the crate's variables cleared and each
/// `(var, value)` set, asserts the child passed, and returns `false`.
pub(crate) fn enter(module: &str, name: &str, vars: &[(&str, &OsStr)]) -> bool {
    if std::env::var_os(MARK).is_some() {
        return true;
    }
    let module = module.split_once("::").map_or("", |(_, rest)| rest);
    let test = format!("{module}::{name}");
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([test.as_str(), "--exact", "--test-threads=1"]);
    cmd.env(MARK, "1");
    for var in CLEARED {
        cmd.env_remove(var);
    }
    for (var, value) in vars {
        cmd.env(var, value);
    }
    let out = cmd.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "child {test} failed:\n{stdout}\n{err}"
    );
    assert!(
        stdout.contains("1 passed"),
        "no test named {test}:\n{stdout}"
    );
    false
}
