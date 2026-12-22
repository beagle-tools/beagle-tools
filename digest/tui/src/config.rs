//! Where the docs live — the store root, the directory holding one folder
//! per collection.
//!
//! Config: `~/.config/beagle/digest.toml` (`$XDG_CONFIG_HOME` honoured). A
//! broken file warns and the defaults apply.
//!
//! Store root, first match wins: `--root` flag → `$BEAGLE_DIGEST_ROOT` →
//! `root` in the config → `$XDG_DATA_HOME/beagle/digest` (so
//! `~/.local/share/beagle/digest`). A leading `~/` is expanded everywhere.
//! The flag/env/config rules live in [`beagle_tui::config`].

use std::path::{Path, PathBuf};

use beagle_tui::config::AppDirs;
use serde::Deserialize;

use crate::error::{Error, Result};

/// The tool's names: config file (`beagle/digest.toml`) and env var
/// (`BEAGLE_DIGEST_ROOT`). No marker and no data-dir discovery: the store
/// is one place, not per working directory.
pub const DIRS: AppDirs = AppDirs {
    app: "digest",
    legacy_env: &[],
    legacy_configs: &[],
    marker: None,
    data_dir: None,
};

/// The config file (`~/.config/beagle/digest.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Default store root.
    pub root: Option<String>,
}

/// The default root under a data home: `<data>/beagle/digest`.
#[must_use]
pub fn default_root(data_home: &Path) -> PathBuf {
    data_home.join("beagle").join("digest")
}

/// Picks the store root from the flag, environment and config, else the
/// default under `data_home`; `None` when nothing applies.
#[must_use]
pub fn resolve_root(
    flag: Option<&str>,
    env: Option<&str>,
    config: &Config,
    data_home: Option<&Path>,
) -> Option<PathBuf> {
    // `cwd` only matters for marker/data-dir discovery, which digest does not use.
    DIRS.find_root(flag, env, config.root.as_deref(), Path::new("."))
        .map(|(root, _)| root)
        .or_else(|| data_home.map(default_root))
}

/// The store root `beagle digest` uses (see the module docs for the order).
/// A broken config warns on stderr and the defaults apply.
///
/// # Errors
/// [`Error::Tool`] when no root is given and there is no home directory.
pub fn root_for(flag: Option<&str>) -> Result<PathBuf> {
    let (config, warning) = DIRS.load_config::<Config>();
    if let Some(warning) = warning {
        eprintln!("beagle digest: warning: {warning}");
    }
    let env_root = DIRS.env_root();
    let data = beagle_utils::paths::xdg_data_home();
    resolve_root(flag, env_root.as_deref(), &config, data.as_deref()).ok_or(Error::Tool {
        tool: "root",
        message: "no store root: pass --root, set BEAGLE_DIGEST_ROOT, or set HOME".to_owned(),
    })
}

#[cfg(test)]
#[path = "tests/config.rs"]
mod tests;
