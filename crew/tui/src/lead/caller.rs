//! The crew.toml a session was started with (`crew/docs/design.md`, "What
//! the deny rules can't catch"): crew records it at every launch, and a
//! lead or the manager running `beagle crew` with another one in
//! `BEAGLE_CREW_CONFIG` (set, changed or unset) is refused.
//!
//! ```text
//! launch ─▶ record "config" = crew.toml crew loaded
//! beagle crew … (lead or manager) ─▶ the crew session among its parents ─▶ its record
//!   ─▶ BEAGLE_CREW_CONFIG (else the default path) is that file? ─▶ go on
//!                                                       └─ no ─▶ refuse, limit.refused
//! ```

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::ports::Host;
use crate::state::{LeadRecord, StateDir};

/// The record key holding the crew.toml a session was started with.
const CONFIG_KEY: &str = "config";

/// Records `config_path` (the crew.toml crew loaded) in `rec`.
pub(super) fn stamp_config(rec: &mut LeadRecord, config_path: &Path) {
    let path = crate::config::expand(config_path).display().to_string();
    rec.extra.insert(CONFIG_KEY.to_owned(), Value::from(path));
}

/// The record of the crew session (a lead or the manager) among the
/// caller's parent processes.
pub(crate) fn caller_record(state: &StateDir, host: &dyn Host) -> Option<LeadRecord> {
    let ancestors = host.ancestors();
    if ancestors.is_empty() {
        return None;
    }
    let mut records: Vec<LeadRecord> = state
        .lead_projects()
        .iter()
        .filter_map(|p| state.read_lead(p).ok().flatten())
        .collect();
    records.extend(state.read_manager().ok().flatten());
    host.presences()
        .into_iter()
        .filter(|p| ancestors.contains(&p.pid) && host.pid_alive(p.pid))
        .find_map(|p| {
            records
                .iter()
                .find(|r| r.session_id == p.session_id)
                .cloned()
        })
}

/// Why the caller may not go on: it runs inside a crew session whose
/// record names another crew.toml than `config` (the one this command
/// would load). `None` outside a crew session, or for a record from
/// before crew recorded it.
pub(crate) fn wrong_config(
    state: &StateDir,
    host: &dyn Host,
    config: Option<&Path>,
) -> Option<String> {
    let rec = caller_record(state, host)?;
    let want = PathBuf::from(rec.extra.get(CONFIG_KEY)?.as_str()?);
    let got = config.map(crate::config::expand);
    if got.as_deref().is_some_and(|g| same_file(g, &want)) {
        return None;
    }
    Some(format!(
        "only the user picks another crew.toml (BEAGLE_CREW_CONFIG); {} uses the one crew \
         gave it, {}",
        rec.name,
        want.display()
    ))
}

/// Whether `a` and `b` name the same file (resolved when both exist).
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
