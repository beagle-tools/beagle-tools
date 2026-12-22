//! Opening a lead's window: a new session (`--session-id`) or a resume
//! (`--resume`), the recipes from `crew/docs/research/lead-launch.md`.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::limits::auto_restarts_today;
use super::seat::name_model_effort;
use super::seat::Seat;
use super::trust::again_command;
use super::window::{trust_message, WaitError, Waiting};
use super::{Crew, Report};
use crate::names;
use crate::ports::{ScoutProject, WindowSpec};
use crate::relay::hook;
use crate::rules::tool_rules_for;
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
        let (dir, configured) = self.lead_dir(project, dir, &mut out)?;
        let label = names::window_label(project, scout.current_task.as_deref());
        let (rec, pid) = match self.launch_new(
            project,
            names::lead_name(project),
            &dir,
            label,
            previous_sessions,
        ) {
            Ok(started) => started,
            Err(e) => {
                self.audit(
                    "lead.start",
                    project,
                    None,
                    "error",
                    json!({ "error": crate::audit::first_line(&e) }),
                );
                return Err(e);
            }
        };
        self.audit_launch("lead.start", &rec, pid, None);
        out.insert(
            0,
            format!(
                "{project}: lead started (session {}, pid {pid}) in {}, window \"{}\"",
                rec.session_id,
                rec.dir.display(),
                rec.window_label
            ),
        );
        if !configured {
            out.push(format!(
                "note: `{project}` is not in crew.toml; to keep its folder, add:\n  \
                 [projects.{project}]\n  dir = \"{}\"  # or repo = \"<owner>/<name>\": crew clones it",
                rec.dir.display()
            ));
        }
        out.extend(self.attach(&rec, scout));
        self.type_line(&rec, "brief", &brief_text(project), &mut out);
        Ok(out)
    }

    /// A brand-new session named `name` in `dir`: the folder-trust and
    /// name checks, the role prompt, the window, and the record. `project`
    /// is empty for the manager.
    pub(super) fn launch_new(
        &self,
        project: &str,
        name: String,
        dir: &Path,
        label: String,
        previous_sessions: Vec<String>,
    ) -> Result<(LeadRecord, u32), String> {
        let real =
            std::fs::canonicalize(dir).map_err(|e| format!("folder {}: {e}", dir.display()))?;
        // Untrusted: the user gets Claude Code's own prompt in their
        // terminal, else (the manager's chat) in the window; nobody else
        // can answer it.
        if !self.host.folder_trusted(&real) && !self.trust_own_folder(&real, project) {
            if !self.waits_for_trust() {
                return Err(trust_message(&real, &again_command(project)));
            }
            self.trust_first(&real, project)?;
        }
        self.name_free(&name, None)?;
        let mut rec = LeadRecord {
            v: 1,
            project: project.to_owned(),
            state: LeadState::Starting,
            session_id: self.host.new_uuid(),
            previous_sessions,
            name,
            dir: real.clone(),
            claude: ClaudeBin {
                path: PathBuf::new(),
                version: None,
            },
            model: String::new(),
            effort: None,
            role_prompt_file: PathBuf::new(),
            role_prompt_sha256: String::new(),
            rex: RexIds::default(),
            pid: None,
            window_label: label,
            started_at: crate::state::rfc3339(self.host.now()),
            restarts: Vec::new(),
            extra: std::collections::BTreeMap::default(),
        };
        let seat = Seat::of(&rec);
        let (model, effort) = self.model_effort(seat)?;
        let claude = self.claude_bin(seat)?;
        let (role, ctx, policy) = self.role_prompt(seat, &real)?;
        super::origin_pin::pin(&mut rec, &policy);
        let written = crate::prompts::write_for_launch(self.state.root(), role, &ctx)
            .map_err(|e| format!("role prompt: {e}"))?;
        rec.model = model;
        rec.effort = effort;
        rec.claude = claude;
        rec.role_prompt_file = written.path;
        rec.role_prompt_sha256 = written.sha256;
        let session_id = rec.session_id.clone();
        let prompt = rec.role_prompt_file.clone();
        let launch = Launch::New {
            session_id: &session_id,
            prompt: &prompt,
        };
        let pid = self.open(&mut rec, &launch, &policy)?;
        Ok((rec, pid))
    }

    /// Resumes a dead lead in a new window. The caller holds the project
    /// lock and checked STOP and scout; this re-checks every sign of life.
    /// `exit_code` is how the old process ended, when known.
    pub(super) fn resume(
        &self,
        mut rec: LeadRecord,
        scout: &ScoutProject,
        exit_code: Option<i32>,
    ) -> Result<Report, String> {
        if let Some(pid) = self.alive(&rec) {
            return self.focus(&mut rec, scout, pid);
        }
        if !self.host.transcript_exists(&rec.session_id) {
            return self.restart_fresh(&rec, scout, exit_code);
        }
        let label = names::window_label(&rec.project, scout.current_task.as_deref());
        let pid = match self.relaunch(&mut rec, label, exit_code) {
            Ok(pid) => pid,
            Err(e) => {
                self.audit(
                    "lead.resume",
                    &rec.project,
                    Some(&rec.session_id),
                    "error",
                    json!({ "error": crate::audit::first_line(&e), "exit_code": exit_code }),
                );
                return Err(e);
            }
        };
        self.audit_launch("lead.resume", &rec, pid, exit_code);
        let mut out = vec![format!(
            "{}: lead resumed (session {}, pid {pid}), window \"{}\"",
            rec.project, rec.session_id, rec.window_label
        )];
        out.extend(self.prompt_warning(&rec));
        out.extend(self.attach(&rec, scout));
        self.type_line(&rec, "restart", &restart_text(), &mut out);
        Ok(out)
    }

    /// Resumes a dead session (lead or manager) in a new window labelled
    /// `label`: the daily restart cap for automatic restarts, the name
    /// check, today's model and effort, and a restart in the record
    /// (with `exit_code`, how the old process ended, when known).
    pub(super) fn relaunch(
        &self,
        rec: &mut LeadRecord,
        label: String,
        exit_code: Option<i32>,
    ) -> Result<u32, String> {
        let now = self.host.now();
        if self.actor != super::Actor::User {
            let cap = self.config.leads.max_restarts_per_day as usize;
            let recent = auto_restarts_today(rec, now);
            if recent >= cap {
                let again = match Seat::of(rec) {
                    Seat::Manager => "beagle crew manager".to_owned(),
                    Seat::Lead(p) => format!("beagle crew lead {p}"),
                };
                return Err(self.refuse(
                    &rec.project,
                    "max_restarts_per_day",
                    format!(
                        "{}: {recent} automatic restart(s) in the last 24 h ([leads] \
                         max_restarts_per_day = {cap}); the user resumes it with `{again}`",
                        rec.name
                    ),
                    json!({ "restarts": recent, "max": cap }),
                ));
            }
        }
        let trusted =
            self.host.folder_trusted(&rec.dir) || self.trust_own_folder(&rec.dir, &rec.project);
        if !self.waits_for_trust() && !trusted {
            // A resume never waits for the user: it reports, and stays
            // stopped until they run the command.
            rec.state = LeadState::Stopped;
            rec.pid = None;
            self.save(rec)?;
            return Err(trust_message(&rec.dir, &again_command(&rec.project)));
        }
        if !trusted {
            if let Err(e) = self.trust_first(&rec.dir, &rec.project) {
                rec.state = LeadState::Stopped;
                rec.pid = None;
                self.save(rec)?;
                return Err(e);
            }
        }
        self.name_free(&rec.name, Some(&rec.session_id))?;
        let policy = self.repo_policy(Seat::of(rec), &rec.dir)?;
        super::origin_pin::pin(rec, &policy);
        let (model, effort) = self.model_effort(Seat::of(rec))?;
        rec.model = model;
        rec.effort = effort;
        rec.claude = self.claude_bin(Seat::of(rec))?;
        rec.window_label = label;
        self.close_old_window(rec);
        let session_id = rec.session_id.clone();
        let pid = self.open(
            rec,
            &Launch::Resume {
                session_id: &session_id,
            },
            &policy,
        )?;
        rec.restarts.push(Restart {
            at: crate::state::rfc3339(now),
            at_unix: now,
            exit_code,
            by: self.actor.as_str().to_owned(),
        });
        self.save(rec)?;
        Ok(pid)
    }

    /// Closes a dead session's own old window, if Rex kept it (a quick
    /// failure stays open).
    pub(super) fn close_old_window(&self, rec: &LeadRecord) {
        if !rec.rex.window_id.is_empty() {
            let _ = self
                .rex
                .close_window(&rec.rex.session_id, &rec.rex.window_id);
        }
    }

    /// Opens the window under the lead's repo rules, waits, records it alive.
    fn open(
        &self,
        rec: &mut LeadRecord,
        launch: &Launch<'_>,
        policy: &crate::repo_rules::Policy,
    ) -> Result<u32, String> {
        let project = rec.project.clone();
        let seat = if Seat::of(rec) == Seat::Manager {
            Seat::Manager
        } else {
            Seat::Lead(&project)
        };
        let token = self.apply_identity(seat, &rec.session_id, policy, &rec.dir)?;
        let hooks = self.install_guard(policy, &rec.dir)?;
        if let Seat::Lead(p) = seat {
            self.audit_rules(p, &rec.session_id, policy);
        }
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
        let rules = tool_rules_for(
            self.config,
            seat.session(),
            policy,
            self.config_path,
            Some(self.state.root()),
        );
        argv.extend(crate::rules::pin(rules, &self.beagle()).args());
        if seat == Seat::Manager {
            // What the user types reaches crew before the model (relay/).
            argv.extend(["--settings".to_owned(), hook::settings_json(&self.beagle())]);
        }
        let argv = super::gh_user::with_token(argv, token);
        let mut spec = WindowSpec {
            session: String::new(),
            label: rec.window_label.clone(),
            cwd: rec.dir.clone(),
            env: self.session_env(seat, &hooks),
            argv,
        };
        spec.env.extend(super::gh_user::gh_repo_env(policy));
        let (session, created) = self.open_window(&mut spec)?;
        // From the user's terminal, show them the window as it starts.
        if self.from_terminal() {
            self.bring_to_front(&session, &created.window_id, &rec.window_label);
        }
        rec.rex = RexIds {
            session_id: session.clone(),
            window_id: created.window_id.clone(),
            block_id: created.block_id.clone(),
        };
        rec.state = LeadState::Starting;
        super::caller::stamp_config(rec, self.config_path);
        seat.save(&self.state, rec)?;
        let again = again_command(&rec.project);
        let waiting = Waiting {
            session: &session,
            created: &created,
            session_id: &rec.session_id,
            dir: &rec.dir,
            label: &rec.window_label,
            again: &again,
        };
        match self.wait_ready(&waiting) {
            Ok(pid) => {
                rec.state = LeadState::Alive;
                rec.pid = Some(pid);
                seat.save(&self.state, rec)?;
                Ok(pid)
            }
            Err(e) => {
                let _ = self.rex.close_window(&session, &created.window_id);
                // The trust dialog needs the user: `stopped`, so the watcher
                // doesn't retry it; anything else is a crash it may resume.
                let (state, e) = match e {
                    WaitError::NeedsUser(e) => (LeadState::Stopped, e),
                    WaitError::Failed(e) => (LeadState::Dead, e),
                };
                rec.state = state;
                rec.pid = None;
                let _ = seat.save(&self.state, rec);
                Err(e)
            }
        }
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
