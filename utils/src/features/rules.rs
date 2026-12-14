//! The rules for turning tools on and off: core tools stay on, a tool's
//! hard needs stay on while it is on (and come on with it), soft uses only
//! warn. The same rules and words serve the CLI and the phone.

use std::fmt;

use super::{find, needed_by, used_by, Feature, Switches};

/// What one `on` or `off` will change, worked out before anything is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Whether the tools are being turned on.
    pub on: bool,
    /// The tools whose state changes, in the order to switch them:
    /// dependents before their needs when turning off, needs first when
    /// turning on.
    pub changes: Vec<&'static Feature>,
    /// Sentences to show before switching: cascades ("also turning on
    /// scout (crew needs it)"), soft-use warnings, tools already so.
    pub notes: Vec<String>,
}

/// Why a switch was refused. Nothing changes when one is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No tool has that name.
    Unknown(String),
    /// Core tools can't be turned off.
    Core(&'static str),
    /// `tool` can't go off while `by` (on, and staying on) needs it.
    Needed {
        /// The tool asked to go off.
        tool: &'static str,
        /// The on tools that hard-need it.
        by: Vec<&'static str>,
    },
}

impl Refusal {
    /// The stable code `beagle serve` answers with (`docs/serve-api.md`).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unknown(_) => "not_found",
            Self::Core(_) => "feature_core",
            Self::Needed { .. } => "feature_needed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => write!(
                f,
                "unknown tool `{name}` — run `beagle features` for the list"
            ),
            Self::Core(id) => write!(f, "{id} is core and can't be turned off"),
            Self::Needed { tool, by } => write!(
                f,
                "{} {} {tool} — turn {} off first: beagle features off {} {tool}",
                by.join(", "),
                if by.len() == 1 { "needs" } else { "need" },
                by.join(", "),
                by.join(" "),
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Works out turning `names` on (`on`) or off against `switches`.
///
/// # Errors
/// A [`Refusal`] for an unknown name, a core tool turned off, or a tool
/// turned off while an on tool that stays on hard-needs it.
pub fn plan(switches: &Switches, on: bool, names: &[&str]) -> Result<Plan, Refusal> {
    let mut asked = Vec::with_capacity(names.len());
    for name in names {
        let feature = find(name).ok_or_else(|| Refusal::Unknown((*name).to_owned()))?;
        if !asked.contains(&feature) {
            asked.push(feature);
        }
    }
    if on {
        Ok(plan_on(switches, &asked))
    } else {
        plan_off(switches, &asked)
    }
}

fn plan_on(switches: &Switches, asked: &[&'static Feature]) -> Plan {
    let mut plan = Plan {
        on: true,
        changes: Vec::new(),
        notes: Vec::new(),
    };
    for feature in asked {
        if switches.is_on(feature.id) && !feature.core {
            plan.notes.push(format!("{} is already on", feature.id));
        }
        add_with_needs(switches, feature, None, &mut plan);
    }
    plan
}

/// Adds `feature` after any of its off needs (depth first), noting each
/// need pulled in by `wanted_by`.
fn add_with_needs(
    switches: &Switches,
    feature: &'static Feature,
    wanted_by: Option<&str>,
    plan: &mut Plan,
) {
    if switches.is_on(feature.id) || plan.changes.contains(&feature) {
        return;
    }
    for need in feature.needs.iter().filter_map(|id| find(id)) {
        add_with_needs(switches, need, Some(feature.id), plan);
    }
    if let Some(by) = wanted_by {
        plan.notes
            .push(format!("also turning on {} ({by} needs it)", feature.id));
    }
    plan.changes.push(feature);
}

fn plan_off(switches: &Switches, asked: &[&'static Feature]) -> Result<Plan, Refusal> {
    let mut plan = Plan {
        on: false,
        changes: Vec::new(),
        notes: Vec::new(),
    };
    for feature in asked {
        if feature.core {
            return Err(Refusal::Core(feature.id));
        }
        if switches.is_on(feature.id) {
            plan.changes.push(feature);
        } else {
            plan.notes.push(format!("{} is already off", feature.id));
        }
    }
    plan.changes = dependents_first(&plan.changes);
    let changes = &plan.changes;
    let staying_on = |f: &Feature| switches.is_on(f.id) && !changes.contains(&f);
    for feature in changes {
        let by: Vec<&str> = needed_by(feature.id)
            .filter(|f| staying_on(f))
            .map(|f| f.id)
            .collect();
        if !by.is_empty() {
            return Err(Refusal::Needed {
                tool: feature.id,
                by,
            });
        }
    }
    let mut notes = Vec::new();
    for feature in changes {
        let users: Vec<&str> = used_by(feature.id)
            .filter(|f| staying_on(f))
            .map(|f| f.id)
            .collect();
        if !users.is_empty() {
            notes.push(format!(
                "{} {} {}: {} on, but the parts that need {} won't work",
                users.join(", "),
                if users.len() == 1 { "uses" } else { "use" },
                feature.id,
                if users.len() == 1 {
                    "it stays"
                } else {
                    "they stay"
                },
                feature.id
            ));
        }
    }
    plan.notes.extend(notes);
    Ok(plan)
}

/// `changes` reordered so a tool comes before every tool it hard-needs.
fn dependents_first(changes: &[&'static Feature]) -> Vec<&'static Feature> {
    let mut ordered: Vec<&'static Feature> = Vec::with_capacity(changes.len());
    let mut left: Vec<&'static Feature> = changes.to_vec();
    while !left.is_empty() {
        // A tool is ready once nothing left still needs it. The registry
        // has no cycles, but take the first one anyway rather than loop.
        let ready = left
            .iter()
            .position(|f| !left.iter().any(|other| other.needs.contains(&f.id)))
            .unwrap_or(0);
        ordered.push(left.remove(ready));
    }
    ordered
}
