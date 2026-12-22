//! Feature switches: which whole beagle tools are turned on.
//!
//! The list is `$XDG_CONFIG_HOME/beagle/features.toml` (so
//! `~/.config/beagle/features.toml`). Every tool is on unless the file says
//! `<tool> = false`, so a missing or empty file means everything is on.
//! Core tools ([`Feature::core`]) and the binary's own commands
//! ([`ALWAYS_ON`]) can never be turned off.
//!
//! This module is the one reader every gate shares (the `beagle`
//! dispatcher, `beagle serve`, `beagle events emit`, agentd): the registry
//! ([`FEATURES`]), the file ([`Switches`]), the rules for turning tools on
//! and off ([`plan`]), and the JSON document the phone reads
//! ([`Document`]). Only `beagle features` writes the file, under its lock.
//!
//! ```
//! use beagle_utils::features::Switches;
//!
//! let switches = Switches::parse("[features]\nrca = false\n");
//! assert!(!switches.is_on("rca"));
//! assert!(switches.is_on("scout"));
//! assert!(switches.is_on("serve"), "core tools are always on");
//! ```

mod doc;
mod file;
mod rules;

pub use doc::{document, Action, Document, Entry, ErrorBody, ErrorDetail, SwitchReport};
pub use file::{SaveError, Switches};
pub use rules::{plan, Plan, Refusal};

use std::ffi::OsStr;
use std::path::PathBuf;

/// One tool that can be listed in `features.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feature {
    /// The id in `features.toml`, the `beagle <id>` subcommand when there
    /// is one, the push `tool` and the serve route prefix (`/v1/<id>`).
    pub id: &'static str,
    /// The name the iPhone app shows.
    pub name: &'static str,
    /// What it is, in a few words, for `beagle features --json` and the app.
    pub summary: &'static str,
    /// Always on: a `false` line for it is ignored with a warning.
    pub core: bool,
    /// Hard needs: this tool can't work without them, so they can't be
    /// turned off while it is on, and turning it on turns them on.
    pub needs: &'static [&'static str],
    /// Soft uses: some parts of this tool need them; turning one off only
    /// warns.
    pub uses: &'static [&'static str],
}

/// Every switchable and core tool, switchable first, each group in
/// alphabetical order.
pub const FEATURES: &[Feature] = &[
    feature("agent", "Agent", "Scheduled agent jobs", &[], &["sandbox"]),
    // crew → sandbox is soft: only sandboxed workers need it.
    feature(
        "crew",
        "Crew",
        "Agent leads that work scout projects",
        &["scout"],
        &["sandbox"],
    ),
    feature(
        "digest",
        "Digest",
        "Daily digests from agent jobs",
        &[],
        &[],
    ),
    feature("rca", "RCA", "Root-cause write-ups", &[], &["agent"]),
    feature(
        "recap",
        "Recap",
        "Plain-language PR recaps",
        &[],
        &["agent"],
    ),
    feature("rex", "Rex", "Rex terminal sessions", &[], &[]),
    feature(
        "sandbox",
        "Sandbox",
        "Sandboxed agent runs",
        &[],
        &["scout"],
    ),
    feature("scout", "Scout", "Multi-step agent projects", &[], &[]),
    feature(
        "standup",
        "Standup",
        "Daily standup reports",
        &[],
        &["agent"],
    ),
    feature("tandem", "Tandem", "Pull request reviews", &[], &["agent"]),
    Feature {
        core: true,
        ..feature("serve", "Server", "The API server for the phone", &[], &[])
    },
    Feature {
        core: true,
        ..feature(
            "server-mode",
            "Server mode",
            "Keeps this Mac awake as a server",
            &[],
            &[],
        )
    },
];

/// The `beagle` binary's own commands: never switches, never gated.
pub const ALWAYS_ON: &[&str] = &[
    "help", "version", "update", "setup", "doctor", "events", "features",
];

const fn feature(
    id: &'static str,
    name: &'static str,
    summary: &'static str,
    needs: &'static [&'static str],
    uses: &'static [&'static str],
) -> Feature {
    Feature {
        id,
        name,
        summary,
        core: false,
        needs,
        uses,
    }
}

/// The registered tool called `id`, core or not.
#[must_use]
pub fn find(id: &str) -> Option<&'static Feature> {
    FEATURES.iter().find(|f| f.id == id)
}

/// The tools that hard-need `id` (crew for scout).
pub fn needed_by(id: &str) -> impl Iterator<Item = &'static Feature> + '_ {
    FEATURES.iter().filter(move |f| f.needs.contains(&id))
}

/// The tools that softly use `id` (rca, recap, standup and tandem for agent).
pub fn used_by(id: &str) -> impl Iterator<Item = &'static Feature> + '_ {
    FEATURES.iter().filter(move |f| f.uses.contains(&id))
}

/// `$XDG_CONFIG_HOME/beagle/features.toml`, falling back to
/// `~/.config/beagle/features.toml`; `None` with neither variable set.
#[must_use]
pub fn path() -> Option<PathBuf> {
    path_from(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Pure form of [`path`], from the raw `$XDG_CONFIG_HOME` and `$HOME`.
#[must_use]
pub fn path_from(xdg_config: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    crate::paths::xdg_config_home_from(xdg_config, home)
        .map(|d| d.join("beagle").join("features.toml"))
}

/// `$XDG_STATE_HOME/beagle/features` (`~/.local/state/beagle/features`):
/// the lock, and what `off` stopped so `on` can restore it. Nobody edits it.
#[must_use]
pub fn state_dir() -> Option<PathBuf> {
    state_dir_from(
        std::env::var_os("XDG_STATE_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Pure form of [`state_dir`], from the raw `$XDG_STATE_HOME` and `$HOME`.
#[must_use]
pub fn state_dir_from(xdg_state: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    crate::paths::xdg_state_home_from(xdg_state, home).map(|d| d.join("beagle").join("features"))
}

/// What `beagle <id> …` prints, on two lines, when `id` is off.
#[must_use]
pub fn off_message(id: &str) -> String {
    format!(
        "beagle {id}: {id} is turned off on this Mac.\n\
         Turn it back on with `beagle features on {id}` \
         (or in the Beagle app: Settings → Features)."
    )
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
