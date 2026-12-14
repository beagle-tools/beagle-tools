//! The macOS Keychain as a [`SecretStore`], kept so that every build of
//! `beagle` can read the sandbox's items without a dialog, including the
//! next one `beagle update` installs: the shared store in
//! [`beagle_utils::keychain`] (items written and read through Apple's
//! `/usr/bin/security`, old items migrated), with the sandbox's own
//! messages.

use super::SecretStore;

/// What a read says when the Keychain wants a click or the item belongs
/// to an older build of `beagle`.
pub const NEEDS_APPROVAL: &str =
    "the Keychain wants approval for this build of beagle; store the token again with `beagle sandbox auth set-claude`";

/// Off macOS there is no Keychain.
const OFF_MACOS: &str = "the Keychain is macOS-only; the sandbox runner needs a Mac";

/// The Keychain under one service name, taking over items from the service
/// older builds used.
#[derive(Debug, Clone)]
pub struct Keychain(beagle_utils::keychain::Keychain);

impl Keychain {
    /// The items under `service`; `legacy` is where older builds
    /// kept them.
    #[must_use]
    pub fn new(service: &str, legacy: &str) -> Self {
        Self(
            beagle_utils::keychain::Keychain::new(service, legacy)
                .needs_approval(NEEDS_APPROVAL)
                .off_macos(OFF_MACOS),
        )
    }
}

impl SecretStore for Keychain {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        self.0.get(account)
    }

    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        self.0.set(account, value)
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        self.0.delete(account)
    }
}
