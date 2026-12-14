//! Small helpers shared by the beagle-tools apps (`tandem`, `rca`,
//! `workflows`).
//!
//! Everything here is std-only unless a feature says otherwise: the `log`
//! module needs the `tracing` feature, `gh` (the GitHub CLI) the `gh`
//! feature, `events` (the phone-notification spools) the `events`
//! feature, `update` (self-update against GitHub releases) the `update`
//! feature, and `features` (the feature switches) the `features` feature. Only code used by two or more apps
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
#[cfg(feature = "tracing")]
pub mod log;
pub mod notify;
pub mod paths;
pub mod process;
pub mod shell;
pub mod text;
#[cfg(feature = "update")]
pub mod update;
