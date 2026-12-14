//! A daemon whose tool is off, started by launchd anyway (a hand edit of
//! `features.toml`, or `off` couldn't remove its unit): it waits instead
//! of exiting, because launchd's `KeepAlive` would restart it every few
//! seconds. When the tool is on again it carries on as the daemon.

use std::time::Duration;

use beagle_utils::features::Switches;

/// How often an idle daemon looks at `features.toml` again.
pub const EVERY: Duration = Duration::from_secs(30);

/// Says once why it waits, then sleeps until `tool` is on.
pub fn until_on(tool: &str) {
    eprintln!(
        "beagle {tool}: {tool} is turned off; waiting until `beagle features on {tool}` \
         (checking every {}s)",
        EVERY.as_secs()
    );
    wait(
        || Switches::load_default().is_on(tool),
        || std::thread::sleep(EVERY),
    );
}

/// Calls `sleep` until `is_on` says yes.
pub fn wait(mut is_on: impl FnMut() -> bool, mut sleep: impl FnMut()) {
    while !is_on() {
        sleep();
    }
}
