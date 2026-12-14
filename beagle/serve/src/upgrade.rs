//! Noticing that the `beagle` binary was upgraded under a running serve.
//!
//! A serve started before `brew upgrade` keeps running from the deleted
//! Cellar file, and the macOS application firewall (which allows incoming
//! connections per binary) then drops every connection to it: TCP
//! connects, the TLS handshake never gets an answer. So serve checks the
//! binary it was started as every [`INTERVAL`] ([`beagle_utils::binwatch`])
//! and exits when it changed; launchd's `KeepAlive` starts the new one.

use beagle_utils::binwatch::Watch;
pub use beagle_utils::binwatch::{replaced, Stamp, EXIT_UPGRADED, INTERVAL};

/// Starts the background check. Exits the process with
/// [`EXIT_UPGRADED`] once the binary changed. Does nothing when the
/// binary can't be found (serving goes on, unwatched).
pub fn spawn_watch() {
    let Some(mut watch) = Watch::this_process() else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("serve-upgrade".into())
        .spawn(move || loop {
            std::thread::sleep(INTERVAL);
            if let Some(why) = watch.poll() {
                eprintln!(
                    "beagle serve: the beagle binary changed ({why}); exiting so launchd \
                     starts the new one (started by hand? run `beagle serve` again)"
                );
                std::process::exit(EXIT_UPGRADED);
            }
        });
    if let Err(e) = spawned {
        eprintln!("beagle serve:   upgrade watch: could not start: {e}");
    }
}
