//! Opening a lead's window: a new session (`--session-id`) or a resume
//! (`--resume`), the recipes from `crew/docs/research/lead-launch.md`.

use std::path::{Path, PathBuf};

use super::{Crew, Report};
use crate::config::RoleName;
use crate::names;
use crate::ports::{Created, ScoutProject, WindowSpec};
use crate::rules::{tool_rules, Session};
use crate::state::{ClaudeBin, LeadRecord, LeadState, Restart, RexIds};

/// Typed into a new lead's pane once Claude is up.
pub fn brief_text(project: &str) -> String {
    format!(
        "[crew] You are the lead for {project}. Read the project and its current task's \
         handoff, then continue."
    )
}

/// Typed into a resumed lead's pane: a lead that died mid-turn doesn't
/// carry on by itself.
pub fn restart_text() -> String {
    "[crew] You were restarted. Re-read your current task's log and handoff, then continue."
        .to_owned()
}

/// Words on Claude's folder-trust dialog. Crew never answers it.
const TRUST_MARKERS: &[&str] = &["one you trust", "trust this folder", "trust the files"];

/// How a window starts Claude.
enum Launch<'a> {
    /// `--session-id <id> --append-system-prompt-file <file>`.
    New {
        session_id: &'a str,
        prompt: &'a Path,
    },
    /// `--resume <id>` (the prompt was snapshotted at the first request).
    Resume { session_id: &'a str },
}

impl Crew<'_> {
    /// Starts a brand-new session for `project`. The caller holds the
    /// locks and has checked STOP, scout and `max_leads`.
    pub(super) fn start_new(
        &self,
        project: &str,
        dir: Option<&Path>,
        scout: &ScoutProject,
        previous_sessions: Vec<String>,
    ) -> Result<Report, String> {
        let mut out = Vec::new();
        let configured = self
            .config
            .projects
            .get(project)
            .map(|p| crate::config::expand(&p.dir));
        let dir = match (dir, &configured) {
            (Some(d), _) => d.to_path_buf(),
            (None, Some(d)) => d.clone(),
            (None, None) => {
                return Err(format!(
                    "no folder for `{project}`: add [projects.{project}] dir to crew.toml, or \
                     pass --dir"
                ))
            }
        };
        let real =
            std::fs::canonicalize(&dir).map_err(|e| format!("folder {}: {e}", dir.display()))?;
        if !self.host.folder_trusted(&real) {
            return Err(trust_message(&real));
        }
        self.name_free(project, None)?;
        let (model, effort) = self.model_effort()?;
        let claude = self.claude_bin()?;
        let ctx = crate::prompts::Context::lead(self.config, project, &real);
        let written =
            crate::prompts::write_for_launch(self.state.root(), crate::prompts::Role::Lead, &ctx)
                .map_err(|e| format!("role prompt: {e}"))?;
        let (prompt, sha) = (written.path, written.sha256);
        let session_id = self.host.new_uuid();
        let label = names::window_label(project, scout.current_task.as_deref());
        let now = self.host.now();
        let mut rec = LeadRecord {
            v: 1,
            project: project.to_owned(),
            state: LeadState::Starting,
            session_id: session_id.clone(),
            previous_sessions,
            name: names::lead_name(project),
            dir: real.clone(),
            claude,
            model,
            effort,
            role_prompt_file: prompt.clone(),
            role_prompt_sha256: sha,
            rex: RexIds::default(),
            pid: None,
            window_label: label,
            started_at: crate::state::rfc3339(now),
            restarts: Vec::new(),
            extra: std::collections::BTreeMap::default(),
        };
        let launch = Launch::New {
            session_id: &session_id,
            prompt: &prompt,
        };
        let pid = self.open(&mut rec, &launch)?;
        out.push(format!(
            "{project}: lead started (session {session_id}, pid {pid}) in {}, window \"{}\"",
            real.display(),
            rec.window_label
        ));
        if configured.is_none() {
            out.push(format!(
                "note: `{project}` is not in crew.toml; to keep its folder, add:\n  \
                 [projects.{project}]\n  dir = \"{}\"",
                real.display()
            ));
        }
        out.extend(self.attach(&rec, scout));
        self.type_line(&rec, &brief_text(project), &mut out);
        Ok(out)
    }

    /// Resumes a dead lead in a new window. The caller holds the project
    /// lock and checked STOP and scout; this re-checks every sign of life.
    pub(super) fn resume(
        &self,
        mut rec: LeadRecord,
        scout: &ScoutProject,
    ) -> Result<Report, String> {
        if let Some(pid) = self.alive(&rec) {
            return self.focus(&mut rec, scout, pid);
        }
        let now = self.host.now();
        if self.actor != super::Actor::User {
            let cap = self.config.leads.max_restarts_per_day as usize;
            let recent = rec
                .restarts
                .iter()
                .filter(|r| r.by != "user" && r.at_unix > now - 86_400)
                .count();
            if recent >= cap {
                return Err(format!(
                    "{}: {recent} automatic restart(s) in the last 24 h ([leads] \
                     max_restarts_per_day = {cap}); the user resumes it with `beagle crew lead {}`",
                    rec.project, rec.project
                ));
            }
        }
        self.name_free(&rec.project, Some(&rec.session_id))?;
        let (model, effort) = self.model_effort()?;
        rec.model = model;
        rec.effort = effort;
        rec.claude = self.claude_bin()?;
        rec.window_label = names::window_label(&rec.project, scout.current_task.as_deref());
        if !rec.rex.window_id.is_empty() {
            // Our own old window, if Rex kept it (a quick failure stays open).
            let _ = self
                .rex
                .close_window(&rec.rex.session_id, &rec.rex.window_id);
        }
        let session_id = rec.session_id.clone();
        let pid = self.open(
            &mut rec,
            &Launch::Resume {
                session_id: &session_id,
            },
        )?;
        rec.restarts.push(Restart {
            at: crate::state::rfc3339(now),
            at_unix: now,
            exit_code: None,
            by: self.actor.as_str().to_owned(),
        });
        self.state.write_lead(&rec)?;
        let mut out = vec![format!(
            "{}: lead resumed (session {session_id}, pid {pid}), window \"{}\"",
            rec.project, rec.window_label
        )];
        out.extend(self.prompt_warning(&rec));
        out.extend(self.attach(&rec, scout));
        self.type_line(&rec, &restart_text(), &mut out);
        Ok(out)
    }

    /// Opens the window, waits for Claude, and records the lead as alive.
    fn open(&self, rec: &mut LeadRecord, launch: &Launch<'_>) -> Result<u32, String> {
        let session = self.rex_session()?;
        let hooks = self.install_guard()?;
        let mut argv = vec![rec.claude.path.display().to_string()];
        match launch {
            Launch::New { session_id, prompt } => {
                argv.extend(["--session-id".to_owned(), (*session_id).to_owned()]);
                argv.extend(name_model_effort(rec));
                argv.push("--append-system-prompt-file".to_owned());
                argv.push(prompt.display().to_string());
            }
            Launch::Resume { session_id } => {
                argv.extend(["--resume".to_owned(), (*session_id).to_owned()]);
                argv.extend(name_model_effort(rec));
            }
        }
        argv.extend(tool_rules(self.config, Session::Lead(&rec.project), self.config_path).args());
        let spec = WindowSpec {
            session: session.clone(),
            label: rec.window_label.clone(),
            cwd: rec.dir.clone(),
            env: self.lead_env(&rec.project, &hooks),
            argv,
        };
        let created = self.rex.new_window(&spec)?;
        rec.rex = RexIds {
            session_id: session.clone(),
            window_id: created.window_id.clone(),
            block_id: created.block_id.clone(),
        };
        rec.state = LeadState::Starting;
        self.state.write_lead(rec)?;
        match self.wait_ready(&session, &created, &rec.session_id, &rec.dir) {
            Ok(pid) => {
                rec.state = LeadState::Alive;
                rec.pid = Some(pid);
                self.state.write_lead(rec)?;
                Ok(pid)
            }
            Err(e) => {
                let _ = self.rex.close_window(&session, &created.window_id);
                rec.state = LeadState::Dead;
                rec.pid = None;
                let _ = self.state.write_lead(rec);
                Err(e)
            }
        }
    }

    /// Waits for `~/.claude/sessions/<pid>.json` with our session id.
    /// Fails (the caller closes the window) when the program exits, the
    /// folder-trust dialog shows, or the wait runs out.
    fn wait_ready(
        &self,
        session: &str,
        created: &Created,
        session_id: &str,
        dir: &Path,
    ) -> Result<u32, String> {
        let polls = (self.timing.ready.as_millis() / self.timing.poll.as_millis().max(1)).max(1);
        let mut screen = String::new();
        for i in 0..polls {
            if self.rex.block_pid(session, &created.block_id)?.is_none() {
                return Err(format!("claude exited at once:\n{}", tail(&screen)));
            }
            if i % 5 == 0 || i + 1 == polls {
                screen = self
                    .rex
                    .capture(session, &created.block_id)
                    .unwrap_or_default();
                if shows_trust_dialog(&screen) {
                    return Err(trust_message(dir));
                }
            }
            let up = self
                .host
                .presences()
                .into_iter()
                .find(|p| p.session_id == session_id && self.host.pid_alive(p.pid));
            if let Some(p) = up {
                let screen = self
                    .rex
                    .capture(session, &created.block_id)
                    .unwrap_or_default();
                if shows_trust_dialog(&screen) {
                    return Err(trust_message(dir));
                }
                return Ok(p.pid);
            }
            self.host.sleep(self.timing.poll);
        }
        Err(format!(
            "claude did not come up within {}s:\n{}",
            self.timing.ready.as_secs(),
            tail(&screen)
        ))
    }

    /// The crew Rex session's id, creating it (first window `manager`).
    fn rex_session(&self) -> Result<String, String> {
        match self.rex.find_session(&self.rex_label)? {
            Some(id) => Ok(id),
            None => self.rex.new_session(&self.rex_label, names::MANAGER_WINDOW),
        }
    }

    /// Writes the push guard into `githooks/` and returns the folder.
    fn install_guard(&self) -> Result<PathBuf, String> {
        let dir = self.state.root().join("githooks");
        let body = beagle_utils::githook::hook_body(&beagle_utils::githook::PushPolicy {
            who: "beagle crew",
            protected: &[],
            refuse_force: true,
        });
        beagle_utils::githook::install(&dir, &body)
            .map_err(|e| format!("push guard {}: {e}", dir.display()))?;
        Ok(dir)
    }

    /// The lead's environment: crew attribution, the push guard as git's
    /// hooksPath, and the light-worker model.
    fn lead_env(&self, project: &str, hooks: &Path) -> Vec<(String, String)> {
        let mut env = vec![
            ("BEAGLE_CREW_ROLE".to_owned(), "lead".to_owned()),
            ("BEAGLE_CREW_PROJECT".to_owned(), project.to_owned()),
            // So `beagle crew ready` in the pane marks this state folder.
            (
                crate::state::STATE_ENV.to_owned(),
                self.state.root().display().to_string(),
            ),
            ("GIT_CONFIG_COUNT".to_owned(), "1".to_owned()),
            ("GIT_CONFIG_KEY_0".to_owned(), "core.hooksPath".to_owned()),
            ("GIT_CONFIG_VALUE_0".to_owned(), hooks.display().to_string()),
        ];
        if let Some(m) = self
            .config
            .role(RoleName::Worker)
            .and_then(|r| r.model.clone())
        {
            env.push(("CLAUDE_CODE_SUBAGENT_MODEL".to_owned(), m));
        }
        env
    }

    fn claude_bin(&self) -> Result<ClaudeBin, String> {
        let runner = self
            .config
            .runner_for(RoleName::Lead)
            .ok_or("crew.toml has no runner for [roles.lead]")?;
        let path = crate::config::expand(&runner.path);
        Ok(ClaudeBin {
            version: self.host.claude_version(&path),
            path,
        })
    }

    /// Attaches the session to the current task, if any; a failure is a
    /// warning (the lead runs either way).
    fn attach(&self, rec: &LeadRecord, scout: &ScoutProject) -> Option<String> {
        let task = scout.current_task.as_deref()?;
        match self.scout.attach(&rec.project, task, &rec.session_id) {
            Ok(()) => Some(format!("attached to scout task {task}")),
            Err(e) => Some(format!("warning: scout task attach {task}: {e}")),
        }
    }
}

fn name_model_effort(rec: &LeadRecord) -> Vec<String> {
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

fn shows_trust_dialog(screen: &str) -> bool {
    let lower = screen.to_lowercase();
    TRUST_MARKERS.iter().any(|m| lower.contains(m))
}

/// Crew never answers the trust dialog for the user.
fn trust_message(dir: &Path) -> String {
    format!(
        "Claude Code has not been trusted in {} yet. Run `claude` there once and accept \
         \"trust this folder\", then start the lead again (crew never answers that dialog \
         for you)",
        dir.display()
    )
}

/// The last lines of a screen, for an error.
fn tail(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    lines[lines.len().saturating_sub(15)..].join("\n")
}
