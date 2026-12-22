//! Who a crew window is for: the manager or one project's lead. The
//! launcher (`launch.rs`) is shared; the few things that differ are here.

use crate::config::RoleName;
use crate::prompts::{self, Context, Role};
use crate::rules::Session;
use crate::state::{LeadRecord, StateDir};

/// The manager or a lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seat<'a> {
    /// `crew-manager` ([`crate::names::manager_name`]), window `manager`.
    Manager,
    /// `lead-<project>`.
    Lead(&'a str),
}

impl<'a> Seat<'a> {
    /// The seat a record belongs to (the manager's has no project).
    pub(crate) fn of(rec: &'a LeadRecord) -> Self {
        if rec.project.is_empty() || rec.name == prompts::MANAGER_NAME {
            Seat::Manager
        } else {
            Seat::Lead(&rec.project)
        }
    }

    /// Its `[roles.*]` table.
    pub(crate) fn role(self) -> RoleName {
        match self {
            Seat::Manager => RoleName::Manager,
            Seat::Lead(_) => RoleName::Lead,
        }
    }

    /// Its tool rules.
    pub(crate) fn session(self) -> Session<'a> {
        match self {
            Seat::Manager => Session::Manager,
            Seat::Lead(p) => Session::Lead(p),
        }
    }

    /// `[roles.manager]` or `[roles.lead]`, for messages.
    pub(crate) fn table(self) -> &'static str {
        match self {
            Seat::Manager => "[roles.manager]",
            Seat::Lead(_) => "[roles.lead]",
        }
    }

    /// Its role prompt, rendered for `dir` under the lead's repo rules
    /// `policy` (ignored for the manager), with every `beagle` command it
    /// is told to run spelled `beagle` (crew's own binary's path, or plain
    /// `beagle`: [`crate::rules::pinned_beagle`]).
    pub(crate) fn prompt(
        self,
        config: &crate::config::Config,
        dir: &std::path::Path,
        beagle: &str,
        policy: &crate::repo_rules::Policy,
    ) -> (Role, Context) {
        let (role, ctx) = match self {
            Seat::Manager => (Role::Manager, Context::manager(config)),
            Seat::Lead(p) => (
                Role::Lead,
                Context::lead_with(config, p, dir, policy.clone()),
            ),
        };
        (role, ctx.with_beagle(beagle))
    }

    /// Writes its record.
    pub(crate) fn save(self, state: &StateDir, rec: &LeadRecord) -> Result<(), String> {
        match self {
            Seat::Manager => state.write_manager(rec),
            Seat::Lead(_) => state.write_lead(rec),
        }
    }
}

/// `--name`, `--model` and (when set) `--effort` for `rec`'s window.
pub(super) fn name_model_effort(rec: &LeadRecord) -> Vec<String> {
    let mut v = vec![
        "--name".to_owned(),
        rec.name.clone(),
        "--model".to_owned(),
        rec.model.clone(),
    ];
    if let Some(e) = &rec.effort {
        v.extend(["--effort".to_owned(), e.clone()]);
    }
    v
}
