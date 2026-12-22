//! The role prompts: what every crew session is told about its job, scout,
//! the brains, messages and who may approve what (`crew/docs/design.md`).
//!
//! The templates are `crew/tui/prompts/*.md`, compiled in. They are generic
//! (this repo is public); everything about the user's setup is filled in at
//! run time from crew.toml. Brains appear by name only, never by path.
//!
//! ```text
//! Context::lead(config, slug, dir) ─┐
//! Context::manager(config) ─────────┼─▶ render(role, ctx) ─▶ text
//!                                   └─▶ write_for_launch(state, role, ctx)
//!                                         ─▶ <state>/prompts/<role>-<sha12>.md
//! ```
//!
//! The lead's prompt carries the rendered worker rules, which it puts at the
//! top of every light worker's brief; a subagent has no prompt file of its
//! own.

mod template;

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::config::{Config, RoleName};

/// The manager's Claude name, its message address.
pub const MANAGER_NAME: &str = "crew-manager";

/// What a role's model shows as when crew.toml sets none.
const DEFAULT_MODEL: &str = "Claude Code's default model";

const MANAGER: &str = include_str!("../../prompts/manager.md");
const LEAD: &str = include_str!("../../prompts/lead.md");
const WORKER: &str = include_str!("../../prompts/worker.md");

/// Which prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The one chat the user talks to.
    Manager,
    /// One per scout project.
    Lead,
    /// A lead's light or sandboxed worker.
    Worker,
}

impl Role {
    /// The prompt file's stem: `manager`, `lead`, `worker`.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Manager => "manager",
            Role::Lead => "lead",
            Role::Worker => "worker",
        }
    }

    fn template(self) -> &'static str {
        match self {
            Role::Manager => MANAGER,
            Role::Lead => LEAD,
            Role::Worker => WORKER,
        }
    }
}

/// Model names per role, as crew.toml sets them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Models {
    /// `[roles.manager] model`.
    pub manager: Option<String>,
    /// `[roles.lead] model`.
    pub lead: Option<String>,
    /// `[roles.worker] model` (light workers).
    pub worker: Option<String>,
    /// `[roles.sandbox_worker] model`, else the worker's.
    pub sandbox_worker: Option<String>,
}

impl Models {
    /// Every role's model from `config`.
    pub fn from_config(config: &Config) -> Self {
        let model = |r| config.role(r).and_then(|r| r.model.clone());
        Self {
            manager: model(RoleName::Manager),
            lead: model(RoleName::Lead),
            worker: model(RoleName::Worker),
            sandbox_worker: model(RoleName::SandboxWorker),
        }
    }
}

/// Everything a prompt is filled in with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// The project slug (empty for the manager).
    pub project: String,
    /// The scout project the lead owns (the slug, by crew's naming rule).
    pub scout_project: String,
    /// The project's folder, as the lead runs in it.
    pub project_dir: PathBuf,
    /// Names of the brains this project's lead may write.
    pub brains: Vec<String>,
    /// `[projects.<slug>] merge_on_green` (legacy; the lead may merge).
    pub merge_on_green: bool,
    /// The lead's repo rules ([`crate::repo_rules`]): its mode, and the
    /// rule file's section for the prompt.
    pub repo: crate::repo_rules::Policy,
    /// Model names.
    pub models: Models,
    /// How the session runs `beagle`: crew's own binary's absolute path,
    /// or empty for plain `beagle` ([`Context::with_beagle`]).
    pub beagle: String,
    /// The manager's Claude name in this crew, when it isn't
    /// [`MANAGER_NAME`] ([`Context::with_manager`]).
    pub manager: Option<String>,
}

impl Context {
    /// A lead's (and its workers') context: `project` is the scout slug,
    /// `dir` the folder the lead runs in (resolved by the caller, since a
    /// project not in crew.toml gets `--dir`).
    pub fn lead(config: &Config, project: &str, dir: &Path) -> Self {
        Self::lead_with(
            config,
            project,
            dir,
            crate::repo_rules::Policy::legacy(config, project),
        )
    }

    /// [`Context::lead`] with the lead's repo rules, as crew resolved them
    /// from the user's rule files ([`crate::repo_rules::resolve`]).
    pub fn lead_with(
        config: &Config,
        project: &str,
        dir: &Path,
        repo: crate::repo_rules::Policy,
    ) -> Self {
        Self {
            project: project.to_owned(),
            scout_project: project.to_owned(),
            project_dir: dir.to_path_buf(),
            brains: config
                .writable_brains(project)
                .into_iter()
                .map(|b| b.name.clone())
                .collect(),
            merge_on_green: config.merge_on_green(project),
            repo,
            models: Models::from_config(config),
            beagle: String::new(),
            manager: None,
        }
    }

    /// The manager's context: models only.
    pub fn manager(config: &Config) -> Self {
        Self {
            models: Models::from_config(config),
            ..Self::default()
        }
    }

    /// This context with every `beagle` command the prompt tells the
    /// session to run spelled `beagle` (crew's own binary's path, see
    /// [`crate::rules::pinned_beagle`]).
    #[must_use]
    pub fn with_beagle(mut self, beagle: &str) -> Self {
        beagle.clone_into(&mut self.beagle);
        self
    }

    /// This context with the manager named `name`
    /// ([`crate::names::manager_name`]).
    #[must_use]
    pub fn with_manager(mut self, name: &str) -> Self {
        self.manager = Some(name.to_owned());
        self
    }

    /// The lead's Claude name, `lead-<project>`.
    pub fn lead_name(&self) -> String {
        lead_name(&self.project)
    }

    fn value(&self, name: &str) -> Option<String> {
        let model = |m: &Option<String>| m.clone().unwrap_or_else(|| DEFAULT_MODEL.to_owned());
        Some(match name {
            "project" => self.project.clone(),
            "scout_project" => self.scout_project.clone(),
            "project_dir" => self.project_dir.display().to_string(),
            "brains" => self.brains.join(", "),
            "beagle" if self.beagle.is_empty() => "beagle".to_owned(),
            "beagle" => self.beagle.clone(),
            "lead_name" => self.lead_name(),
            "manager_name" => self
                .manager
                .clone()
                .unwrap_or_else(|| MANAGER_NAME.to_owned()),
            "manager_model" => model(&self.models.manager),
            "lead_model" => model(&self.models.lead),
            "worker_model" => model(&self.models.worker),
            "sandbox_worker_model" => model(&self.models.sandbox_worker),
            "worker_rules" => render(Role::Worker, self).trim_end().to_owned(),
            "repo_rules" => self.repo.prompt_section().trim_end().to_owned(),
            _ => return None,
        })
    }

    fn flag(&self, name: &str) -> Option<bool> {
        match name {
            "may_merge" => Some(self.merge_on_green || self.repo.may_merge()),
            "push_main" => Some(self.repo.push_main()),
            "user_merges" => {
                Some(!self.merge_on_green && !self.repo.may_merge() && !self.repo.push_main())
            }
            "repo_rules" => Some(self.repo.file.is_some()),
            "writes_brains" => Some(!self.brains.is_empty()),
            "pinned_beagle" => Some(!self.beagle.is_empty() && self.beagle != "beagle"),
            _ => None,
        }
    }
}

/// A lead's Claude name: `lead-<project>`.
pub fn lead_name(project: &str) -> String {
    format!("lead-{project}")
}

/// The prompt for `role`, filled in from `ctx`.
pub fn render(role: Role, ctx: &Context) -> String {
    template::fill(role.template(), &|n| ctx.value(n), &|n| ctx.flag(n))
}

/// The lowercase hex SHA-256 of a rendered prompt (the lead record's
/// `role_prompt_sha256`).
pub fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// A prompt written for a launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// `<state>/prompts/<role>-<sha12>.md`, for `--append-system-prompt-file`.
    pub path: PathBuf,
    /// The full SHA-256 of the text, for the session's record.
    pub sha256: String,
}

/// Renders `role`'s prompt and writes it to `<state_dir>/prompts/` (folder
/// `0700`, file `0600`), named by its hash, so the same text is written
/// once and a changed prompt gets a new file. The write is atomic.
pub fn write_for_launch(state_dir: &Path, role: Role, ctx: &Context) -> io::Result<Written> {
    let text = render(role, ctx);
    let sha256 = sha256_hex(&text);
    let dir = state_dir.join("prompts");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    let path = dir.join(format!("{}-{}.md", role.as_str(), &sha256[..12]));
    if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let tmp = dir.join(format!(
            ".{}-{}.{}.tmp",
            role.as_str(),
            &sha256[..12],
            std::process::id()
        ));
        fs::write(&tmp, &text)?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, &path)?;
    }
    Ok(Written { path, sha256 })
}
