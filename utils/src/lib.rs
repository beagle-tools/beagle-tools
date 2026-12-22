//! Small helpers shared by the beagle-tools tools (`beagle` and `serve`,
//! `agent`, `crew`, `rca`, `recap`, `sandbox`, `scout`, `server-mode`,
//! `standup`, `tandem`).
//!
//! Everything here is std-only unless a feature says otherwise: the `log`
//! module needs the `tracing` feature, `gh` (the GitHub CLI) the `gh`
//! feature, `events` (the phone-notification spools) the `events`
//! feature, `update` (self-update against GitHub releases) the `update`
//! feature, `features` (the feature switches) the `features` feature, and `keychain`
//! (the macOS Keychain, readable across upgrades) the `keychain` feature. Only code used by two or more apps
//! belongs in this crate, and app-specific error types stay in the apps.

pub mod agent_env;
pub mod binwatch;
pub mod claude_tools;
pub mod duration;
#[cfg(feature = "events")]
pub mod events;
pub mod exposure;
#[cfg(feature = "features")]
pub mod features;
pub mod firewall;
pub mod fs;
#[cfg(feature = "gh")]
pub mod gh;
#[cfg(unix)]
pub mod githook;
#[cfg(feature = "keychain")]
pub mod keychain;
#[cfg(feature = "tracing")]
pub mod log;
pub mod notify;
pub mod paths;
pub mod process;
pub mod shell;
pub mod text;
#[cfg(feature = "update")]
pub mod update;

#[cfg(test)]
#[path = "tests/env.rs"]
mod env_tests;
#[cfg(test)]
#[path = "tests/child.rs"]
mod test_child;
