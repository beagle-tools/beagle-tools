//! Loading the push key once `beagle serve` is already answering.
//!
//! Serving starts with push held ([`super::HeldSender`]); the key loads on
//! its own thread, read from the Keychain without a dialog
//! ([`crate::secrets::Keychain::non_interactive`]), and the sender is
//! swapped in when it loads. A Keychain item that needs approval (typical
//! right after an update changed the binary) leaves push off with
//! [`crate::secrets::NEEDS_APPROVAL`] in the log, instead of hanging every
//! connection on a dialog nobody can see.

use std::sync::Arc;

use super::devices::DeviceStore;
use super::{sender_from, source, SharedSender};
use crate::config::Config;
use crate::machine::Machine;
use crate::secrets::SecretStore;

/// Loads the push key from the environment, `store` or `config` and, when
/// it loads, swaps it into `sender` (naming this Mac as `machine` in every
/// payload). Anything else leaves `sender` as it was.
///
/// # Errors
/// Why push stays as it was (not set up, a Keychain item that needs
/// approval, a broken key), as a line for a person; never key material.
pub fn install(
    config: &Config,
    env: &dyn Fn(&str) -> Option<String>,
    store: &dyn SecretStore,
    devices: Arc<DeviceStore>,
    sender: &SharedSender,
    machine: Option<Arc<Machine>>,
) -> Result<String, String> {
    let loaded =
        source::resolve(config, env, store)?.ok_or("not configured, events are only logged")?;
    let summary = loaded.summary();
    let fresh = sender_from(Some(loaded), devices, machine)?;
    *sender
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = fresh;
    Ok(summary)
}

/// Runs [`install`] on its own thread with `store`, logging how it went
/// (`what` names the occasion: "push" at startup, "push reload" after a
/// secrets sync). Returns at once; the caller never waits on the store.
///
/// # Errors
/// The thread could not start.
pub fn spawn<S>(
    what: &'static str,
    config: Config,
    store: S,
    devices: Arc<DeviceStore>,
    sender: SharedSender,
    machine: Option<Arc<Machine>>,
) -> std::io::Result<std::thread::JoinHandle<()>>
where
    S: SecretStore + Send + 'static,
{
    std::thread::Builder::new()
        .name("serve-push-load".into())
        .spawn(move || {
            let phones = devices.path().display().to_string();
            match install(
                &config,
                &source::process_env,
                &store,
                devices,
                &sender,
                machine,
            ) {
                Ok(summary) => {
                    eprintln!("beagle serve:   {what}: on (APNs), {summary}; phones in {phones}");
                }
                Err(why) => eprintln!("beagle serve:   {what}: off: {why}"),
            }
        })
}

#[cfg(test)]
#[path = "../tests/push_startup.rs"]
mod tests;
