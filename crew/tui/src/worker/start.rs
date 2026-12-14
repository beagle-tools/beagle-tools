//! `beagle crew worker run|resume`: a lead's sandboxed workers, started
//! and resumed under crew's limits (STOP, `max_workers_per_lead`,
//! `max_auto_resumes`, `max_extra_spend`).

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{budget_usd, set_workers, task_key, used, workers, Worker, RUNNING};
use crate::lead::{Actor, Crew, Report};
use crate::state::rfc3339;
use crate::system::valid_sandbox_id;

/// The largest plan crew copies.
const MAX_PLAN: u64 = 1 << 20;

/// Stops only the user resumes.
const USER_ONLY: &[&str] = &["blocked_auth", "critical_command"];

impl Crew<'_> {
    /// `beagle crew worker run <plan> [--task NN]`: starts a sandboxed
    /// worker on the calling lead's task (its current one by default).
    pub fn worker_run(&self, plan: &Path, task: Option<&str>) -> Result<Report, String> {
        let (project, current) = self.worker_caller("worker run")?;
        self.refuse_if_stopped(&project)?;
        let task = match task.map(str::to_owned).or(current) {
            Some(t) if !t.is_empty() && !t.starts_with('-') => t,
            _ => {
                return Err(format!(
                    "no task to report into: start one (`beagle scout task start {project} \
                     <NN>`) or pass --task NN"
                ))
            }
        };
        let text = self.worker_plan(&project, plan)?;
        let _lock = self.lock(&project)?;
        let mut rec = self
            .state
            .read_lead(&project)?
            .ok_or_else(|| format!("no lead recorded for `{project}`"))?;
        let mut all = workers(&rec);
        let running = all.iter().filter(|w| w.status == RUNNING).count();
        let max = self.config.limits.max_workers_per_lead as usize;
        if running >= max {
            return Err(self.refuse(
                &project,
                "max_workers_per_lead",
                format!(
                    "{running} sandboxed worker(s) already running ([limits] \
                     max_workers_per_lead = {max}); wait for one to stop"
                ),
                json!({ "running": running, "max": max }),
            ));
        }
        let copy = self.plan_copy(plan, &text)?;
        let fail = |e: String| {
            self.audit(
                "worker.run",
                &project,
                None,
                "error",
                json!({ "task": task, "error": crate::audit::first_line(&e) }),
            );
            e
        };
        self.host.sandbox_plan_check(&copy).map_err(|e| {
            fail(format!(
                "the plan doesn't pass `beagle sandbox plan check`:\n{e}"
            ))
        })?;
        let started = self
            .host
            .sandbox_run(&copy, &project, &task)
            .map_err(|e| fail(format!("beagle sandbox run: {e}")))?;
        let role = self.config.role(crate::config::RoleName::SandboxWorker);
        let claude = (
            role.and_then(|r| r.model.clone()),
            role.and_then(|r| r.effort.clone()),
        );
        all.push(Worker {
            sandbox_id: started.id.clone(),
            task: task.clone(),
            run_dir: started.run_dir.display().to_string(),
            attempts: 1,
            budget_usd: budget_usd(&text),
            status: RUNNING.to_owned(),
            started_at: rfc3339(self.host.now()),
            ..Worker::default()
        });
        set_workers(&mut rec, &all);
        self.state.write_lead(&rec)?;
        self.audit(
            "worker.run",
            &project,
            None,
            "ok",
            json!({
                "sandbox_id": started.id,
                "task": task,
                "model": claude.0,
                "effort": claude.1,
            }),
        );
        Ok(vec![
            format!(
                "worker sbx-{} started on task {task}: {}",
                started.id,
                started.run_dir.display()
            ),
            "crew tells you in this pane when it stops".to_owned(),
        ])
    }

    /// `beagle crew worker resume <id> [--plan edited.md]`: the calling
    /// lead resumes its own stopped worker, within the caps. A cap refusal
    /// blocks the task for the user.
    pub fn worker_resume(&self, id: &str, plan: Option<&Path>) -> Result<Report, String> {
        let (project, _) = self.worker_caller("worker resume")?;
        self.refuse_if_stopped(&project)?;
        if !valid_sandbox_id(id) {
            return Err(format!("not a sandbox id: {id:?}"));
        }
        let text = plan.map(|p| self.worker_plan(&project, p)).transpose()?;
        let _lock = self.lock(&project)?;
        let mut rec = self
            .state
            .read_lead(&project)?
            .ok_or_else(|| format!("no lead recorded for `{project}`"))?;
        let mut all = workers(&rec);
        let Some(i) = all.iter().position(|w| w.sandbox_id == id) else {
            return Err(self.refuse(
                &project,
                "owner",
                format!("sbx-{id} is not a worker of `{project}`; a lead resumes only its own"),
                json!({ "sandbox_id": id }),
            ));
        };
        let w = all[i].clone();
        match w.status.as_str() {
            RUNNING => return Err(format!("sbx-{id} is still running")),
            "done" => {
                return Err(format!(
                    "sbx-{id} is done; start a new worker for more work"
                ))
            }
            s if USER_ONLY.contains(&s) => {
                return Err(self.refuse(
                    &project,
                    "user_only",
                    format!(
                        "sbx-{id} stopped {s}: only the user resumes it (`beagle sandbox \
                         resume`); block the task for them"
                    ),
                    json!({ "sandbox_id": id, "reason": s }),
                ))
            }
            _ => {}
        }
        let caps = &self.config.workers.sandbox;
        let (resumes, _) = used(&all, &w.task);
        let budget = text.as_deref().map_or(w.budget_usd, budget_usd);
        let extra = self.resume_caps(&project, &all, &w, budget)?;
        let copy = match &text {
            Some(t) => Some(self.plan_copy(plan.unwrap_or(Path::new("plan.md")), t)?),
            None => None,
        };
        if let Some(c) = &copy {
            self.host
                .sandbox_plan_check(c)
                .map_err(|e| format!("the plan doesn't pass `beagle sandbox plan check`:\n{e}"))?;
        }
        let result = self.host.sandbox_resume(id, copy.as_deref());
        self.audit(
            "worker.resume",
            &project,
            None,
            if result.is_ok() { "ok" } else { "error" },
            json!({
                "sandbox_id": id,
                "task": w.task,
                "resumes": resumes + 1,
                "extra_spend_usd": extra,
                "plan": copy.is_some(),
            }),
        );
        result.map_err(|e| format!("beagle sandbox resume: {e}"))?;
        let w = &mut all[i];
        w.resumes += 1;
        w.attempts += 1;
        w.extra_spend_usd += extra;
        w.budget_usd = budget;
        w.stop_requested = None;
        RUNNING.clone_into(&mut w.status);
        set_workers(&mut rec, &all);
        self.state.write_lead(&rec)?;
        Ok(vec![format!(
            "worker sbx-{id} resumed (resume {} of {} for task {})",
            resumes + 1,
            caps.max_auto_resumes,
            task_key(&all[i].task)
        )])
    }

    /// Refuses a resume past `max_auto_resumes` or `max_extra_spend` (and
    /// blocks the task); else the USD the resume adds to the Budget.
    fn resume_caps(
        &self,
        project: &str,
        all: &[Worker],
        w: &Worker,
        budget: f64,
    ) -> Result<f64, String> {
        let caps = &self.config.workers.sandbox;
        let (resumes, spent) = used(all, &w.task);
        let key = task_key(&w.task);
        if resumes >= caps.max_auto_resumes {
            return Err(self.refuse_and_block(
                project,
                w,
                "max_auto_resumes",
                &format!(
                    "{resumes} of {} resumes for task {key} are used",
                    caps.max_auto_resumes
                ),
            ));
        }
        let extra = (budget - w.budget_usd).max(0.0);
        if spent + extra > caps.max_extra_spend + 1e-9 {
            return Err(self.refuse_and_block(
                project,
                w,
                "max_extra_spend",
                &format!(
                    "the plan adds ${extra:.2} to the Budget; ${spent:.2} of ${:.2} extra is \
                     used for task {key}",
                    caps.max_extra_spend
                ),
            ));
        }
        Ok(extra)
    }

    /// The calling lead's project and current task. Only a lead runs
    /// workers: anyone else is refused (`limit.refused`, role).
    fn worker_caller(&self, verb: &str) -> Result<(String, Option<String>), String> {
        if self.actor != Actor::Lead {
            return Err(self.refuse(
                "",
                "role",
                format!(
                    "only a lead runs `beagle crew {verb}`, from its own pane (a {} may not); \
                     the user runs `beagle sandbox` directly",
                    self.actor.as_str()
                ),
                json!({ "verb": verb }),
            ));
        }
        let caller = self.brain_caller()?;
        Ok((caller.project, caller.task))
    }

    /// The plan's text with `[roles.sandbox_worker]`'s model and effort,
    /// run as the lead's repo identity ([`Self::worker_identity`]).
    fn worker_plan(&self, project: &str, plan: &Path) -> Result<String, String> {
        let meta = std::fs::metadata(plan).map_err(|e| format!("{}: {e}", plan.display()))?;
        if !meta.is_file() || meta.len() > MAX_PLAN {
            return Err(format!(
                "{}: not a plan file (at most 1 MB)",
                plan.display()
            ));
        }
        let text = std::fs::read_to_string(plan).map_err(|e| format!("{}: {e}", plan.display()))?;
        let text = crate::sandbox_plan::with_sandbox_worker_model(&text, self.config)?;
        self.worker_identity(project, &text)
    }

    /// `text` as the identity of the rule file matching the lead's repo:
    /// `as <gh_user>` on `## Repo` (whatever login the lead wrote) and
    /// `author = "<git_name> <git_email>"`, the same author the lead's
    /// commits carry. Unchanged when no rule (or no identity) matches.
    fn worker_identity(&self, project: &str, text: &str) -> Result<String, String> {
        let Some(dir) = self.state.read_lead(project)?.map(|r| r.dir) else {
            return Ok(text.to_owned());
        };
        let policy = crate::repo_rules::resolve(self.config, self.config_path, project, &dir)
            .map_err(|p| format!("repo rules: {}", p.join("; ")))?;
        let Some(id) = policy.identity() else {
            return Ok(text.to_owned());
        };
        let (name, email) = self.git_author(id)?;
        let author = format!("{name} <{email}>");
        let out = crate::sandbox_plan::with_identity(text, id.gh_user.as_deref(), Some(&author))?;
        self.audit(
            "identity.applied",
            project,
            None,
            "ok",
            json!({ "login": id.gh_user, "repo": policy.repo, "for": "worker" }),
        );
        Ok(out)
    }

    /// A copy of the plan in crew's state (`workers/plans/<uuid>/<name>`),
    /// keeping its file name (the sandbox id falls back to it).
    fn plan_copy(&self, plan: &Path, text: &str) -> Result<PathBuf, String> {
        let name = plan
            .file_name()
            .filter(|n| !n.is_empty())
            .map_or_else(|| "plan.md".into(), ToOwned::to_owned);
        let dir = self
            .state
            .dir(&format!("workers/plans/{}", self.host.new_uuid()))
            .map_err(|e| format!("crew state: {e}"))?;
        let path = dir.join(name);
        beagle_utils::fs::write_atomic_with_mode(&path, text.as_bytes(), 0o600)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Refuses a resume by a cap (`limit.refused`) and blocks the task for
    /// the user.
    fn refuse_and_block(&self, project: &str, w: &Worker, limit: &str, what: &str) -> String {
        let id = &w.sandbox_id;
        let question = format!(
            "Sandbox worker sbx-{id} can't be resumed by its lead: {what} ([workers.sandbox] \
             {limit}). Resume it yourself (`beagle sandbox resume {id} --detach`) or drop it."
        );
        let blocked = self.scout.block(project, &w.task, &question);
        let msg = self.refuse(
            project,
            limit,
            format!("{what} ([workers.sandbox] {limit})"),
            json!({ "sandbox_id": id, "task": w.task }),
        );
        match blocked {
            Ok(()) => format!("{msg}; task {} is blocked for the user", w.task),
            Err(e) => format!(
                "{msg}; blocking task {} failed: {e}; block it yourself",
                w.task
            ),
        }
    }
}
