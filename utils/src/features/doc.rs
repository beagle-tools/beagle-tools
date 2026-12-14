//! The JSON `beagle features --json` prints and `GET /v1/features` will
//! answer: every tool with its state and relations, plus the file's
//! problems. Public API: field names are pinned by tests.

use serde::{Deserialize, Serialize};

use super::{needed_by, Switches, FEATURES};

/// The whole list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// Every registered tool, in registry order.
    pub features: Vec<Entry>,
    /// What was wrong with `features.toml`, as sentences to show.
    pub problems: Vec<String>,
}

/// One tool in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The tool's id (`rca`).
    pub id: String,
    /// The name the app shows (`RCA`).
    pub name: String,
    /// Whether it is on (core tools always are).
    pub on: bool,
    /// Whether it can never be turned off.
    pub core: bool,
    /// Tools it hard-needs.
    pub needs: Vec<String>,
    /// Tools it softly uses.
    pub uses: Vec<String>,
    /// Tools that hard-need it.
    pub needed_by: Vec<String>,
    /// What it is, in a few words.
    pub summary: String,
}

/// One step a switch took (or, on a dry run, would take).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// What the step is (`rca off`).
    pub what: String,
    /// Whether it worked.
    pub ok: bool,
    /// A sentence about it.
    pub message: String,
}

/// What `beagle features on|off … --json` prints on success: the list as
/// it now stands (as it would be, on a dry run) and the steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchReport {
    /// The list after the switch.
    #[serde(flatten)]
    pub document: Document,
    /// Whether nothing was written.
    pub dry_run: bool,
    /// The steps, in order.
    pub actions: Vec<Action>,
}

/// What `beagle features … --json` prints when it refuses or fails; the
/// same shape as `beagle serve`'s error bodies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// The error.
    pub error: ErrorDetail,
}

/// The code and message of an [`ErrorBody`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    /// Stable: `not_found`, `feature_core`, `feature_needed`, `feature_busy`,
    /// `internal`.
    pub code: String,
    /// For a person, shown as is.
    pub message: String,
}

/// The list as `switches` has it.
#[must_use]
pub fn document(switches: &Switches) -> Document {
    let ids = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect();
    Document {
        features: FEATURES
            .iter()
            .map(|f| Entry {
                id: f.id.to_owned(),
                name: f.name.to_owned(),
                on: switches.is_on(f.id),
                core: f.core,
                needs: ids(f.needs),
                uses: ids(f.uses),
                needed_by: needed_by(f.id).map(|n| n.id.to_owned()).collect(),
                summary: f.summary.to_owned(),
            })
            .collect(),
        problems: switches.problems().to_vec(),
    }
}
