//! The macOS Keychain as a [`SecretStore`]: one generic-password item per
//! name (account = the name, service = [`SERVICE`]), kept so that **every
//! build of `beagle` reads it without a dialog**, including the next one
//! `brew upgrade` or `beagle update` installs. It is the shared store in
//! [`beagle_utils::keychain`]: items are written and read through Apple's
//! `/usr/bin/security` (the same signed binary across upgrades, so the
//! Keychain keeps trusting it), values go in on stdin, never on a command
//! line.
//!
//! Off macOS there is no Keychain: reads find nothing (push falls back to
//! the environment and `[push]`), writes fail with what to do instead.
//!
//! Older builds stored the items under [`LEGACY_SERVICE`] through the
//! Security framework, bound to the ad-hoc-signed build that made them. A
//! read that finds no new item tries the old one: the build that made it
//! reads it and moves it to [`SERVICE`]; any other build gets
//! [`NEEDS_APPROVAL`] (run `beagle serve secrets sync` once). Only that old
//! read can ask: [`Keychain::non_interactive`] never shows a dialog, so
//! `beagle serve`, `beagle doctor` and `beagle server-mode` never wait on a
//! click.

use super::SecretStore;

/// The Keychain service the items are stored under.
pub const SERVICE: &str = "dev.beagletools.serve.v2";

/// Where builds before [`SERVICE`] kept them ([`Keychain`] moves them over).
pub const LEGACY_SERVICE: &str = "dev.beagletools.serve";

/// What a read says when the only item is an older build's it can't read.
pub const NEEDS_APPROVAL: &str =
    "the push key in the Keychain was stored by an older beagle — run \
     `beagle serve secrets sync` once (later updates keep it)";

/// Off macOS there is no Keychain.
const OFF_MACOS: &str =
    "the Keychain is macOS-only; set BEAGLE_APNS_* in the server's environment instead";

/// The Keychain under one service name.
#[derive(Debug, Clone)]
pub struct Keychain(beagle_utils::keychain::Keychain);

impl Default for Keychain {
    /// [`SERVICE`], letting a read of an old item show the Keychain's
    /// dialog (for a person at a terminal).
    fn default() -> Self {
        Self(Self::store(SERVICE, LEGACY_SERVICE).interactive())
    }
}

impl Keychain {
    /// The items under `service`, taking over those under `legacy`; never
    /// shows a dialog.
    #[must_use]
    pub fn new(service: &str, legacy: &str) -> Self {
        Self(Self::store(service, legacy))
    }

    /// The default service, read without ever showing a dialog.
    #[must_use]
    pub fn non_interactive() -> Self {
        Self::new(SERVICE, LEGACY_SERVICE)
    }

    fn store(service: &str, legacy: &str) -> beagle_utils::keychain::Keychain {
        beagle_utils::keychain::Keychain::new(service, legacy)
            .needs_approval(NEEDS_APPROVAL)
            .off_macos(OFF_MACOS)
    }
}

impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        self.0.get(name)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<bool, String> {
        self.0.delete(name)
    }
}
