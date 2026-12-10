//! The macOS Keychain as a [`SecretStore`], the same way `beagle serve
//! secrets` keeps its keys (`beagle/serve/src/secrets/keychain.rs`): one
//! generic-password item per account under a service, through the
//! Security framework, so a value is never on a command line (`security
//! add-generic-password -w` would show it in `ps`).
//!
//! Reads never show a dialog: the runner works detached, where a "beagle
//! wants to use your confidential information" prompt would hang it. A
//! read the Keychain wants approved (after an upgrade changed the binary)
//! fails with [`NEEDS_APPROVAL`]; storing the token again makes the new
//! binary its owner.

use super::SecretStore;

/// What a read says when the Keychain wants a click or the item belongs
/// to an older build of `beagle`.
pub const NEEDS_APPROVAL: &str =
    "the Keychain wants approval for this build of beagle; store the token again with `beagle sandbox auth set-claude`";

/// The Keychain under one service name.
#[derive(Debug, Clone)]
pub struct Keychain {
    service: String,
}

impl Keychain {
    /// The items under `service`.
    #[must_use]
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework::passwords;

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;
    /// `errSecInteractionNotAllowed`: the read would have shown a dialog.
    const INTERACTION_NOT_ALLOWED: i32 = -25308;
    /// `errSecAuthFailed`: the item belongs to an older build of beagle.
    const AUTH_FAILED: i32 = -25293;

    #[allow(clippy::needless_pass_by_value)]
    fn describe(e: security_framework::base::Error) -> String {
        format!("Keychain: {e}")
    }

    pub fn get(service: &str, account: &str) -> Result<Option<String>, String> {
        // Held for the read: Keychain calls fail instead of prompting.
        let _quiet = SecKeychain::disable_user_interaction().map_err(describe)?;
        match passwords::get_generic_password(service, account) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| format!("Keychain item {service} is not UTF-8")),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) if e.code() == INTERACTION_NOT_ALLOWED || e.code() == AUTH_FAILED => {
                Err(super::NEEDS_APPROVAL.to_owned())
            }
            Err(e) => Err(describe(e)),
        }
    }

    pub fn set(service: &str, account: &str, value: &str) -> Result<(), String> {
        passwords::set_generic_password(service, account, value.as_bytes()).map_err(describe)
    }

    pub fn delete(service: &str, account: &str) -> Result<bool, String> {
        match passwords::delete_generic_password(service, account) {
            Ok(()) => Ok(true),
            Err(e) if e.code() == NOT_FOUND => Ok(false),
            Err(e) if e.code() == AUTH_FAILED => Err(format!(
                "the Keychain refused to replace the token (made by another build of beagle): \
                 run `security delete-generic-password -s {service} -a {account}`, then set it again"
            )),
            Err(e) => Err(describe(e)),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    const OFF_MACOS: &str = "the Keychain is macOS-only; the sandbox runner needs a Mac";

    // Same signature as the macOS one.
    #[allow(clippy::unnecessary_wraps)]
    pub fn get(_: &str, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    pub fn set(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err(OFF_MACOS.to_owned())
    }

    pub fn delete(_: &str, _: &str) -> Result<bool, String> {
        Err(OFF_MACOS.to_owned())
    }
}

impl SecretStore for Keychain {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        imp::get(&self.service, account)
    }

    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        imp::set(&self.service, account, value)
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        imp::delete(&self.service, account)
    }
}
