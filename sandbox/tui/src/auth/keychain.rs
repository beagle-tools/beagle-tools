//! The macOS Keychain as a [`SecretStore`]: one generic-password item per
//! account under a service, kept so that **every build of `beagle` can read
//! it without a dialog**, including the next one `beagle update` installs.
//!
//! **Why not the Security framework directly.** `beagle` is ad-hoc signed,
//! so each build is a different app to the Keychain. An item the framework
//! creates is bound to the build that created it (its access list and its
//! partition list name that build's code hash), and the next build's read
//! fails with `errSecAuthFailed`, or shows a dialog that hangs a detached
//! run. `security add-generic-password -A` does not help: the item's
//! partition list still shuts out ad-hoc builds.
//!
//! **What this does instead.** Items are written and read through Apple's
//! `/usr/bin/security` ([`super::security::Cli`]). It creates them, so it is the
//! app they trust, and it is the same signed binary across `beagle`
//! upgrades: reads never ask. The value is stored base64-encoded (`security
//! find-generic-password -w` prints values with a newline, such as a PEM,
//! as hex, so raw values would read back ambiguously) and goes in on stdin,
//! never on a command line.
//!
//! ```text
//!   beagle (any build) ── security -i (stdin: add-generic-password … -w <base64>) ──▶ item <service>
//!   beagle (any build) ── security find-generic-password -s <service> -a <account> -w ──▶ base64 ──▶ value
//!
//!   item missing? ──▶ the old item <legacy> (made by one build through the framework):
//!        same build ──▶ read it (no dialog), copy it to <service>, delete the old one
//!        other build ──▶ NEEDS_APPROVAL: store it again once; later upgrades keep it
//! ```
//!
//! New items live under a new service name so `security` is never pointed
//! at an old item: reading one of those through it would show a dialog.
//! Deleting one through it does not (checked by hand on macOS 26), so
//! storing a value also removes the old item, whichever build made it.

use super::security::Tool;
use super::SecretStore;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;

/// What a read says when the Keychain wants a click or the item belongs
/// to an older build of `beagle`.
pub const NEEDS_APPROVAL: &str =
    "the Keychain wants approval for this build of beagle; store the token again with `beagle sandbox auth set-claude`";

/// `security` exits 44 when no item matches.
const NOT_FOUND: i32 = 44;

/// `security -i` reads at most ~4 KiB per line; longer values would be cut.
const MAX_LINE: usize = 4000;

/// The Keychain under one service name, taking over items from the service
/// older builds used.
#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // read on macOS only
pub struct Keychain {
    service: String,
    legacy: String,
}

impl Keychain {
    /// The items under `service`; `legacy` is where older builds
    /// kept them.
    #[must_use]
    pub fn new(service: &str, legacy: &str) -> Self {
        Self {
            service: service.to_owned(),
            legacy: legacy.to_owned(),
        }
    }
}

/// Reads an item an older build stored: (service, account) to its value.
pub(crate) type ReadLegacy<'a> = dyn Fn(&str, &str) -> Result<Option<String>, String> + 'a;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The store's logic over a `security` tool and a reader of the old items,
/// so tests can run it with fakes.
pub(crate) struct Shared<'a> {
    pub(crate) service: &'a str,
    pub(crate) legacy: &'a str,
    pub(crate) tool: &'a dyn Tool,
    /// Reads an old item with the Security framework, never prompting.
    pub(crate) read_legacy: &'a ReadLegacy<'a>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Whether `s` can go unquoted on a `security -i` line.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Shared<'_> {
    pub(crate) fn get(&self, account: &str) -> Result<Option<String>, String> {
        let ran = self.tool.run(
            &[
                "find-generic-password",
                "-s",
                self.service,
                "-a",
                account,
                "-w",
            ],
            None,
        )?;
        match ran.code {
            Some(0) => STANDARD
                .decode(ran.stdout.trim_end())
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .map(Some)
                .ok_or_else(|| {
                    format!(
                        "the Keychain item {}/{account} is unreadable; store it again",
                        self.service
                    )
                }),
            Some(NOT_FOUND) => self.migrate(account),
            other => Err(format!(
                "the Keychain could not read {}/{account} (security exit {other:?})",
                self.service
            )),
        }
    }

    /// An item only the old service has: read it (works for the build
    /// that made it) and move it to the new service.
    fn migrate(&self, account: &str) -> Result<Option<String>, String> {
        let Some(value) = (self.read_legacy)(self.legacy, account)? else {
            return Ok(None);
        };
        // A failed copy still returns the value; the next read tries again.
        let _ = self.set(account, &value);
        Ok(Some(value))
    }

    pub(crate) fn set(&self, account: &str, value: &str) -> Result<(), String> {
        if !plain(self.service) || !plain(account) {
            return Err(format!(
                "Keychain: bad item name {}/{account}",
                self.service
            ));
        }
        let line = format!(
            "add-generic-password -U -s {} -a {account} -w {}\n",
            self.service,
            STANDARD.encode(value)
        );
        if line.len() > MAX_LINE {
            return Err(format!(
                "Keychain: {account} is too long to store ({} bytes)",
                value.len()
            ));
        }
        // Never show what security printed: it can echo the line back.
        let ran = self.tool.run(&["-i"], Some(&line))?;
        if ran.code != Some(0) {
            return Err(format!(
                "the Keychain refused to store {}/{account} (security exit {:?})",
                self.service, ran.code
            ));
        }
        // The new item wins over the old one; removing it is tidiness.
        let _ = self.remove(self.legacy, account);
        Ok(())
    }

    pub(crate) fn delete(&self, account: &str) -> Result<bool, String> {
        let new = self.remove(self.service, account)?;
        let old = self.remove(self.legacy, account)?;
        Ok(new || old)
    }

    fn remove(&self, service: &str, account: &str) -> Result<bool, String> {
        let ran = self.tool.run(
            &["delete-generic-password", "-s", service, "-a", account],
            None,
        )?;
        match ran.code {
            Some(0) => Ok(true),
            Some(NOT_FOUND) => Ok(false),
            other => Err(format!(
                "the Keychain could not delete {service}/{account} (security exit {other:?})"
            )),
        }
    }
}

#[cfg(target_os = "macos")]
mod legacy {
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework::passwords;

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;
    /// `errSecInteractionNotAllowed`: the read would have shown a dialog.
    const INTERACTION_NOT_ALLOWED: i32 = -25308;
    /// `errSecAuthFailed`: the item belongs to another build of beagle.
    const AUTH_FAILED: i32 = -25293;

    /// An item an older `beagle` stored through the framework; never
    /// shows a dialog.
    pub fn get(service: &str, account: &str) -> Result<Option<String>, String> {
        // Held for the read: Keychain calls fail instead of prompting.
        let _quiet =
            SecKeychain::disable_user_interaction().map_err(|e| format!("Keychain: {e}"))?;
        match passwords::get_generic_password(service, account) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| format!("Keychain item {service} is not UTF-8")),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) if e.code() == INTERACTION_NOT_ALLOWED || e.code() == AUTH_FAILED => {
                Err(super::NEEDS_APPROVAL.to_owned())
            }
            Err(e) => Err(format!("Keychain: {e}")),
        }
    }
}

#[cfg(target_os = "macos")]
impl Keychain {
    fn shared<'a>(&'a self, tool: &'a dyn Tool) -> Shared<'a> {
        Shared {
            service: &self.service,
            legacy: &self.legacy,
            tool,
            read_legacy: &legacy::get,
        }
    }
}

#[cfg(target_os = "macos")]
impl SecretStore for Keychain {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        self.shared(&super::security::Cli).get(account)
    }

    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        self.shared(&super::security::Cli).set(account, value)
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        self.shared(&super::security::Cli).delete(account)
    }
}

/// Off macOS there is no Keychain.
#[cfg(not(target_os = "macos"))]
const OFF_MACOS: &str = "the Keychain is macOS-only; the sandbox runner needs a Mac";

#[cfg(not(target_os = "macos"))]
impl SecretStore for Keychain {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Err(OFF_MACOS.to_owned())
    }

    fn delete(&self, _: &str) -> Result<bool, String> {
        Err(OFF_MACOS.to_owned())
    }
}

#[cfg(test)]
#[path = "keychain_tests.rs"]
mod tests;
