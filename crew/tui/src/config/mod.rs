//! `~/.config/beagle/crew.toml`: the user's crew config (`crew/docs/design.md`,
//! "crew.toml"). Crew reads it and never writes it.
//!
//! [`load`] parses (unknown keys are errors) and validates, returning every
//! problem at once; any crew command refuses to act on an invalid file.
//! Missing tables and keys take the safe defaults: no sandbox auto-resume,
//! no extra spend, three leads, and no brain writable unless listed.

mod check;
mod folders;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use check::{check, check_claude_version, check_with_state, parse_version, valid_slug};
pub use folders::{default_work_root, Project};

/// The runners crew can start. Only Claude Code in v1.
pub const KNOWN_RUNNERS: &[&str] = &["claude"];

/// The effort levels Claude Code accepts.
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// The whole file. Every table is optional; see each type for its defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where crew clones `repo` projects: `<work_root>/<project>/`. Unset:
    /// [`default_work_root`]. Must be outside crew's state folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_root: Option<PathBuf>,
    /// The folder of repo rule files (`crew/docs/design.md`, "Repo rules"):
    /// absolute or `~`. Unset: `crew/repos/` beside this crew.toml
    /// ([`crate::repo_rules::dir`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_rules_dir: Option<PathBuf>,
    /// `[runners.<name>]`: where each runner's binary lives.
    #[serde(default)]
    pub runners: BTreeMap<String, Runner>,
    /// `[roles.*]`: each role's runner, model, effort and tool rules.
    #[serde(default)]
    pub roles: Roles,
    /// `[[brains]]`: the Obsidian brains crew may read and write.
    #[serde(default)]
    pub brains: Vec<Brain>,
    /// `[projects.<slug>]`: scout projects with a repo or a folder.
    #[serde(default)]
    pub projects: BTreeMap<String, Project>,
    /// `[defaults]`: for projects not under `[projects]`.
    #[serde(default)]
    pub defaults: Defaults,
    /// `[workers.*]`.
    #[serde(default)]
    pub workers: Workers,
    /// `[leads]`: crash handling and retirement.
    #[serde(default)]
    pub leads: Leads,
    /// `[limits]`.
    #[serde(default)]
    pub limits: Limits,
    /// `[brain_scan]`: what the brain-write secret scan lets through.
    #[serde(default)]
    pub brain_scan: BrainScan,
}

/// `[runners.<name>]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runner {
    /// The binary, absolute (`~` allowed): Rex panes don't use the
    /// interactive shell's PATH.
    pub path: PathBuf,
    /// The oldest version crew will start (`X.Y.Z`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<String>,
}

/// `[roles.*]`. The manager, lead and worker roles must each name a model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roles {
    /// The one chat the user talks to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<Role>,
    /// One per open scout project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<Role>,
    /// Light workers: subagents inside a lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<Role>,
    /// Sandboxed workers; [`Config::role`] falls back to `worker`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_worker: Option<Role>,
}

/// One role's settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// A [`KNOWN_RUNNERS`] name with a `[runners.<name>]` table.
    #[serde(default = "default_runner")]
    pub runner: String,
    /// The model id or alias passed to `--model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// One of [`EFFORTS`]; unset leaves the runner's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Tool rules added to the role's built-in allow rules (manager, lead).
    #[serde(default)]
    pub allow: Vec<String>,
    /// Tool rules added to the role's built-in denies (manager, lead).
    #[serde(default)]
    pub deny: Vec<String>,
    /// The manager's folder (manager only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
}

fn default_runner() -> String {
    "claude".to_owned()
}

/// Which `[roles.*]` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleName {
    /// `[roles.manager]`.
    Manager,
    /// `[roles.lead]`.
    Lead,
    /// `[roles.worker]`.
    Worker,
    /// `[roles.sandbox_worker]`, else `[roles.worker]`.
    SandboxWorker,
}

/// `[[brains]]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brain {
    /// What `[projects.*] brains` and `[defaults] brains` call it.
    pub name: String,
    /// The user's checkout, for reads.
    pub path: PathBuf,
    /// The repo crew's own clone pushes to.
    pub remote: String,
    /// The brain's folder inside that repo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
}

/// `[defaults]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// Brains a project not under `[projects]` may write.
    #[serde(default)]
    pub brains: Vec<String>,
}

/// `[workers.*]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workers {
    /// `[workers.sandbox]`.
    #[serde(default)]
    pub sandbox: SandboxWorkers,
}

/// Stop reasons the watcher may resume by itself, when listed in
/// `[workers.sandbox] auto_resume`: the ones a plain resume can fix. The
/// others need an answer, a bigger Budget or the user (see
/// `crew/docs/design.md`, "Stop handling").
pub const AUTO_RESUMABLE: &[&str] = &["killed", "no_progress"];

/// `[workers.sandbox]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SandboxWorkers {
    /// Stop reasons the watcher resumes by itself, under the caps (none).
    /// `false` (the old spelling) is the empty list.
    #[serde(deserialize_with = "check::reasons_or_false")]
    pub auto_resume: Vec<String>,
    /// Resumes through crew per scout task, by the watcher or the lead
    /// (2); past it only the user resumes.
    pub max_auto_resumes: u32,
    /// USD a lead may add to a worker's Budget on resume, per task (0).
    pub max_extra_spend: f64,
}

impl Default for SandboxWorkers {
    fn default() -> Self {
        Self {
            auto_resume: Vec::new(),
            max_auto_resumes: 2,
            max_extra_spend: 0.0,
        }
    }
}

/// `[leads]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Leads {
    /// Resume a lead that crashed (not one that exited 0).
    pub auto_resume: bool,
    /// Restarts per lead per day before it stays dead (3).
    pub max_restarts_per_day: u32,
    /// How long a retiring lead gets for its write-up: `<n>s|m|h` (`20m`).
    pub retire_timeout: String,
    /// How long `beagle crew stop` waits for the lead's handoff (`5m`).
    pub stop_timeout: String,
}

impl Default for Leads {
    fn default() -> Self {
        Self {
            auto_resume: true,
            max_restarts_per_day: 3,
            retire_timeout: "20m".to_owned(),
            stop_timeout: "5m".to_owned(),
        }
    }
}

/// `[limits]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Live leads at once (3).
    pub max_leads: u32,
    /// Running sandboxed workers per lead (1).
    pub max_workers_per_lead: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_leads: 3,
            max_workers_per_lead: 1,
        }
    }
}

/// `[brain_scan]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrainScan {
    /// Addresses allowed in brain notes.
    #[serde(default)]
    pub email_allowlist: Vec<String>,
}

impl Config {
    /// A role's table; `SandboxWorker` falls back to `worker`.
    pub fn role(&self, name: RoleName) -> Option<&Role> {
        match name {
            RoleName::Manager => self.roles.manager.as_ref(),
            RoleName::Lead => self.roles.lead.as_ref(),
            RoleName::Worker => self.roles.worker.as_ref(),
            RoleName::SandboxWorker => self
                .roles
                .sandbox_worker
                .as_ref()
                .or(self.roles.worker.as_ref()),
        }
    }

    /// The runner a role uses, when it is configured.
    pub fn runner_for(&self, name: RoleName) -> Option<&Runner> {
        self.runners.get(&self.role(name)?.runner)
    }

    /// Whether `project`'s lead may merge on green (off unless listed).
    pub fn merge_on_green(&self, project: &str) -> bool {
        self.projects.get(project).is_some_and(|p| p.merge_on_green)
    }

    /// The brains `project`'s lead may write: its own list, else
    /// `[defaults] brains` (empty by default).
    pub fn writable_brains(&self, project: &str) -> Vec<&Brain> {
        let names = self
            .projects
            .get(project)
            .map_or(&self.defaults.brains, |p| &p.brains);
        self.brains
            .iter()
            .filter(|b| names.contains(&b.name))
            .collect()
    }

    /// `[leads] retire_timeout` in seconds, when it is well formed.
    pub fn retire_timeout_secs(&self) -> Option<u64> {
        parse_duration(&self.leads.retire_timeout)
    }

    /// `[leads] stop_timeout` in seconds, when it is well formed.
    pub fn stop_timeout_secs(&self) -> Option<u64> {
        parse_duration(&self.leads.stop_timeout)
    }

    /// This config with every default filled in: `~` expanded in every
    /// path and `[roles.sandbox_worker]` copied from `worker` when unset.
    /// What `config check` prints.
    #[must_use]
    pub fn resolved(&self) -> Config {
        let mut c = self.clone();
        let expand = |p: &mut PathBuf| *p = expand(p);
        c.runners.values_mut().for_each(|r| expand(&mut r.path));
        c.brains.iter_mut().for_each(|b| expand(&mut b.path));
        c.projects
            .values_mut()
            .filter_map(|p| p.dir.as_mut())
            .for_each(expand);
        c.work_root = self.work_root();
        if let Some(dir) = c.repo_rules_dir.as_mut() {
            expand(dir);
        }
        if let Some(dir) = c.roles.manager.as_mut().and_then(|m| m.dir.as_mut()) {
            expand(dir);
        }
        if c.roles.sandbox_worker.is_none() {
            c.roles.sandbox_worker = c.roles.worker.clone();
        }
        c
    }
}

/// The env var naming the crew.toml to use when `--config` is not given.
/// Crew sets it in the manager's session, so the manager's `beagle crew`
/// commands read the same file it was started with.
pub const CONFIG_ENV: &str = "BEAGLE_CREW_CONFIG";

/// `$BEAGLE_CREW_CONFIG`, else `~/.config/beagle/crew.toml` (honouring
/// `XDG_CONFIG_HOME`).
pub fn default_path() -> Option<PathBuf> {
    beagle_utils::paths::env_path(CONFIG_ENV).or_else(|| {
        beagle_utils::paths::xdg_config_home().map(|d| d.join("beagle").join("crew.toml"))
    })
}

/// Reads, parses and validates `path`. `Err` holds every problem, each a
/// line a user can act on (`roles.lead.effort: …`).
pub fn load(path: &Path) -> Result<Config, Vec<String>> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            vec!["not found; `beagle crew setup` writes a starter one".to_owned()]
        } else {
            vec![format!("read: {e}")]
        }
    })?;
    let config = parse(&text)?;
    let problems = check(&config);
    if problems.is_empty() {
        Ok(config)
    } else {
        Err(problems)
    }
}

/// Parses without validating. A syntax error or unknown key is one problem.
pub fn parse(text: &str) -> Result<Config, Vec<String>> {
    toml::from_str(text).map_err(|e| vec![e.message().to_owned() + &location(text, &e)])
}

fn location(text: &str, e: &toml::de::Error) -> String {
    e.span().map_or_else(String::new, |span| {
        let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
        format!(" (line {line})")
    })
}

/// `~` → `$HOME`.
pub fn expand(path: &Path) -> PathBuf {
    beagle_utils::paths::expand_tilde(path)
}

/// `<n>s`, `<n>m` or `<n>h` in seconds.
pub fn parse_duration(text: &str) -> Option<u64> {
    let (n, unit) = text.split_at(text.len().checked_sub(1)?);
    let n: u64 = n.parse().ok().filter(|_| !n.starts_with('+'))?;
    let scale = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return None,
    };
    n.checked_mul(scale).filter(|s| *s > 0)
}
