//! Tests for crew: the CLI, crew.toml, the tool rules and the role prompts.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
// panicking is the correct failure mode in tests
// `Crew::stop_all` as a path doesn't meet `run`'s higher-ranked closure bound.
#![allow(clippy::redundant_closure_for_method_calls)]

mod audit;
mod brain;
mod brain_land;
mod brain_race;
mod brain_read;
mod cli;
mod clone_login;
mod config;
mod config_env;
mod dialog;
mod dialog_relay;
mod dialog_watch;
mod drills;
mod gh_logins;
mod ghapi;
mod ghapi_graphql;
mod ghapi_run;
mod ghread;
mod ghread_run;
mod identity_cleared;
mod input;
mod killswitch;
mod lead;
mod manager;
mod names;
mod needs_you;
mod needs_you_batch;
mod origin_pin;
mod pinned;
mod pr_state;
mod project_cli;
mod project_cli_parse;
mod prompts;
mod prompts_answers;
mod prompts_dialogs;
mod prompts_merge_loop;
mod prompts_no_commands;
mod prompts_quiet;
mod prompts_stuck;
mod refresh;
mod refresh_watch;
mod relay;
mod relay_abuse;
mod relay_all;
mod relay_codes;
mod relay_fragments;
mod relay_peer;
mod relay_pending_guard;
mod relay_plain;
mod relay_route;
mod relay_send;
mod relay_sentences;
mod repo_identity;
mod repo_rules;
mod repo_rules_docs;
mod repo_rules_launch;
mod repo_rules_match;
mod reports;
mod rules;
mod rules_apply;
mod rules_apply_refused;
mod sandbox_plan;
mod security;
mod setup;
mod skill;
mod status;
mod stop;
mod stuck;
mod stuck_watch;
mod sweep;
mod terminal;
mod trust;
mod trust_own;
mod tui_actions;
mod tui_audit;
mod tui_data;
mod tui_detail;
mod tui_keymap;
mod tui_screen;
mod watch;
mod watch_upgrade;
mod workdir;
mod worker_identity;
mod worker_stops;
mod workers;
mod worktrees;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// A temp folder holding a fake `claude` (version 2.1.306), a brain and a
/// project folder, plus a valid crew.toml that names them.
pub(crate) struct Fixture {
    pub dir: TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        std::fs::write(&claude, "#!/bin/sh\necho '2.1.306 (Claude Code)'\n").unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(dir.path().join("brain")).unwrap();
        std::fs::create_dir_all(dir.path().join("alpha")).unwrap();
        Self { dir }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A valid config using only required keys plus one project and brain.
    pub fn toml(&self) -> String {
        format!(
            r#"
[runners.claude]
path = "{claude}"
min_version = "2.1.300"

[roles.manager]
model = "claude-sonnet-4-5"
effort = "medium"

[roles.lead]
model = "opus"
effort = "high"
deny = ["Bash(terraform apply:*)"]

[roles.worker]
model = "haiku"

[[brains]]
name = "personal"
path = "{brain}"
remote = "git@example.com:me/brains.git"
subdir = "personal"

[projects.alpha]
dir = "{alpha}"
brains = ["personal"]
"#,
            claude = self.path("claude").display(),
            brain = self.path("brain").display(),
            alpha = self.path("alpha").display(),
        )
    }

    /// Writes `text` as crew.toml and returns its path.
    pub fn write(&self, text: &str) -> PathBuf {
        let p = self.path("crew.toml");
        std::fs::write(&p, text).unwrap();
        p
    }
}

/// The problems `load` reports for `text`, or panics if it is valid.
pub(crate) fn problems(path: &Path) -> Vec<String> {
    crate::config::load(path).expect_err("expected problems")
}
