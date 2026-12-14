//! A lead's lifecycle (`crew/docs/design.md`, "Lead lifecycle"): `start`, `lead` (focus,
//! resume, `--fresh`), `stop` and `ready`. Everything runs through [`Crew`], which holds
//! the config and the [`ports`](crate::ports) so tests drive it with fakes.
//!
//! ```text
//! start ──▶ STOP? slug? project open? ──▶ leads.lock ▶ <p>.lock
//!             recorded + alive ──▶ focus          recorded + dead ──▶ resume
//!             none ──▶ max_leads ▶ folder trust ▶ name free ▶ prompt ▶ window
//!                       ▶ wait for ~/.claude/sessions ▶ record ▶ scout attach ▶ brief
//! trust ──▶ untrusted: the user or manager asked? open the window anyway, focus it, say
//!           "click Yes" once, wait for ~/.claude.json (never a key; Ctrl-C, timeout or
//!           "No, exit" close it ▶ stopped). The watcher, sweep, a lead: refuse ▶ stopped
//! lead  ──▶ <p>.lock ▶ alive (block, presence, pgrep) ──▶ focus, else resume
//! stop  ──▶ <p>.lock ▶ handoff nudge ▶ wait for `ready` ▶ /exit ▶ SIGTERM ▶ close
//! retire ─▶ <p>.lock ▶ `· retiring` ▶ lessons + handoff nudge ▶ ready | retire_timeout
//!             ▶ stop ▶ leads/retired/                       (retire.rs)
//! recover ▶ dead? exit 0 or /exit typed → stopped; else resume under the cap (upkeep.rs;
//!           no transcript → a new session, fresh.rs)
//! sweep ──▶ every record vs scout, plus unknown sessions and windows        (sweep.rs)
//! stop --all ▶ STOP ▶ every lead (one shared handoff wait) ▶ manager ▶ sandboxes (killswitch.rs)
//! every state change ──▶ Crew::audit ──▶ audit.jsonl                       (crate::audit)
//! ```

mod cleanup;
mod clone;
mod fresh;
pub(crate) mod gh_user;
pub mod identity;
mod killswitch;
mod launch;
mod limits;
pub(crate) mod manager;
mod pane;
mod retire;
pub(crate) mod seat;
mod stop;
mod sweep;
pub(crate) mod trust;
mod upkeep;
mod window;

use std::path::Path;
use std::time::Duration;

use crate::config::Config;
use crate::names;
use crate::ports::{Host, Rex, Scout, ScoutProject};
use crate::state::{LeadRecord, LeadState, StateDir};
use seat::Seat;

pub use killswitch::{running_sandboxes, STOP_ALL_HANDOFF};
pub use launch::{brief_text, restart_text};
pub use limits::caller_actor;
pub use pane::MAX_LINE;
pub use retire::{retire_text, Retire};
pub use stop::stop_text;
pub use sweep::{Finding, SweepOptions};
pub use trust::Trusted;
pub use upkeep::Recovery;
pub use window::BEAGLE_BIN_ENV;

/// Who ran a crew command: `BEAGLE_CREW_ROLE` (set in every session crew
/// starts), narrowed by [`caller_actor`] to a crew session found
/// among the command's parent processes. Either signal can only lower what
/// the caller may do, never raise it. Not a boundary against code that
/// detaches itself from its session on purpose (see
/// `crew/docs/design.md`, "What the deny rules can't catch").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// A terminal with no crew variables.
    User,
    /// The manager chat.
    Manager,
    /// A lead.
    Lead,
    /// `beagle crew watch`.
    Watcher,
    /// `beagle crew sweep` run by hand.
    Sweep,
}

impl Actor {
    /// From `BEAGLE_CREW_ROLE`.
    pub fn from_env() -> Self {
        match std::env::var("BEAGLE_CREW_ROLE").as_deref() {
            Ok("manager") => Self::Manager,
            Ok("lead") => Self::Lead,
            Ok("watcher") => Self::Watcher,
            Ok("sweep") => Self::Sweep,
            _ => Self::User,
        }
    }

    /// The word in records and messages.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Manager => "manager",
            Self::Lead => "lead",
            Self::Watcher => "watcher",
            Self::Sweep => "sweep",
        }
    }
}

/// How long crew waits for things; tests shrink them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// For Claude's presence file after opening a window (30 s).
    pub ready: Duration,
    /// Between polls (300 ms).
    pub poll: Duration,
    /// For `/exit` to end the process (15 s), and again after SIGTERM.
    pub exit: Duration,
    /// For the user to answer Claude Code's folder-trust prompt (5 min).
    pub trust: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            ready: Duration::from_secs(30),
            poll: Duration::from_millis(300),
            exit: Duration::from_secs(15),
            trust: Duration::from_secs(300),
        }
    }
}

/// Everything a lifecycle command needs.
pub struct Crew<'a> {
    /// The validated crew.toml.
    pub config: &'a Config,
    /// Where it was read from (denied to edits by path).
    pub config_path: &'a Path,
    /// Crew's state folder.
    pub state: StateDir,
    /// Rex.
    pub rex: &'a dyn Rex,
    /// The machine.
    pub host: &'a dyn Host,
    /// Scout.
    pub scout: &'a dyn Scout,
    /// The Rex session label (`crew`, or a test's own).
    pub rex_label: String,
    /// Who is asking.
    pub actor: Actor,
    /// Waits.
    pub timing: Timing,
}

impl std::fmt::Debug for Crew<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crew")
            .field("state", &self.state)
            .field("rex_label", &self.rex_label)
            .field("actor", &self.actor)
            .finish_non_exhaustive()
    }
}

/// What a command did, line by line, for stdout.
pub type Report = Vec<String>;

impl Crew<'_> {
    /// `beagle crew start <project> [--dir D]`.
    pub fn start(&self, project: &str, dir: Option<&Path>) -> Result<Report, String> {
        names::check_slug(project)?;
        self.refuse_lead_role(project, "start")?;
        self.refuse_if_stopped(project)?;
        let scout = self.open_project(project)?;
        let _leads = self.lock("leads")?;
        let _lock = self.lock(project)?;
        if let Some(mut rec) = self.state.read_lead(project)? {
            if let Some(pid) = self.alive(&rec) {
                return self.focus(&mut rec, &scout, pid);
            }
            self.check_max_leads(project)?;
            return self.resume(rec, &scout, None);
        }
        self.check_max_leads(project)?;
        self.start_new(project, dir, &scout, Vec::new())
    }

    /// `beagle crew lead <project> [--fresh]`: focus a live lead, resume a
    /// dead one, or (`--fresh`) replace its session with a new one.
    pub fn lead(&self, project: &str, fresh: bool) -> Result<Report, String> {
        names::check_slug(project)?;
        self.refuse_lead_role(project, "lead")?;
        let _leads = self.lock("leads")?;
        let _lock = self.lock(project)?;
        let Some(mut rec) = self.state.read_lead(project)? else {
            return Err(format!(
                "no lead recorded for `{project}`; start one with `beagle crew start {project}`"
            ));
        };
        if fresh {
            self.refuse_if_stopped(project)?;
            let scout = self.open_project(project)?;
            let mut out = Vec::new();
            if self.alive(&rec).is_some() {
                out.extend(self.stop_locked(&mut rec, false)?);
            }
            self.check_max_leads(project)?;
            let mut previous = rec.previous_sessions.clone();
            let old = rec.session_id.clone();
            previous.push(old.clone());
            let dir = rec.dir.clone();
            let started = self.start_new(project, Some(&dir), &scout, previous);
            let new = self.state.read_lead(project)?.map(|r| r.session_id);
            self.audit(
                "lead.fresh",
                project,
                new.as_deref(),
                if started.is_ok() { "ok" } else { "error" },
                serde_json::json!({ "previous_session": old }),
            );
            out.extend(started?);
            return Ok(out);
        }
        if let Some(pid) = self.alive(&rec) {
            let scout = self.scout.project(project)?.unwrap_or(ScoutProject {
                status: "unknown".to_owned(),
                current_task: None,
            });
            return self.focus(&mut rec, &scout, pid);
        }
        self.refuse_if_stopped(project)?;
        let scout = self.open_project(project)?;
        self.check_max_leads(project)?;
        self.resume(rec, &scout, None)
    }

    /// `beagle crew stop <project> [--now]`.
    pub fn stop(&self, project: &str, now: bool) -> Result<Report, String> {
        names::check_slug(project)?;
        let _lock = self.lock(project)?;
        let Some(mut rec) = self.state.read_lead(project)? else {
            return Err(format!("no lead recorded for `{project}`"));
        };
        self.stop_locked(&mut rec, now)
    }

    /// `beagle crew ready <project>`: the lead says its handoff is written.
    /// Takes no lock: `stop` holds the project's lock while it waits.
    pub fn ready(&self, project: &str) -> Result<Report, String> {
        names::check_slug(project)?;
        self.state.mark_ready(project, self.host.now())?;
        Ok(vec![format!("{project}: handoff marked ready")])
    }

    /// The scout project, refusing a missing or closed one.
    fn open_project(&self, project: &str) -> Result<ScoutProject, String> {
        match self.scout.project(project)? {
            None => Err(format!("no scout project `{project}`")),
            Some(p) if p.is_closed() => Err(format!(
                "scout project `{project}` is {}; crew runs leads only for open projects",
                p.status
            )),
            Some(p) => Ok(p),
        }
    }

    pub(crate) fn lock(&self, name: &str) -> Result<crate::state::Lock, String> {
        self.state
            .lock(name)
            .map_err(|e| format!("lock {name}: {e}"))
    }

    /// Any sign of life, in the design's order: the Rex block's process,
    /// the presence file with a running pid that still runs `claude`, then
    /// a `claude` whose command line names the session id. Resuming a live
    /// session would make a twin, so every check counts; a reused pid
    /// (a stale presence file) or a `less <id>.jsonl` doesn't.
    pub fn alive(&self, rec: &LeadRecord) -> Option<u32> {
        if !rec.rex.block_id.is_empty() {
            if let Ok(Some(pid)) = self.rex.block_pid(&rec.rex.session_id, &rec.rex.block_id) {
                if self.host.pid_alive(pid) {
                    return Some(pid);
                }
            }
        }
        let presence = self.host.presences().into_iter().find(|p| {
            p.session_id == rec.session_id
                && self.host.pid_alive(p.pid)
                && self.runs_claude(rec, p.pid)
        });
        if let Some(p) = presence {
            return Some(p.pid);
        }
        self.host
            .pgrep(&rec.session_id)
            .into_iter()
            .find(|&pid| self.is_session(rec, pid))
    }

    /// Refuses when a live session other than `own` holds `name`.
    fn name_free(&self, name: &str, own: Option<&str>) -> Result<(), String> {
        let taken = self.host.presences().into_iter().find(|p| {
            p.name.as_deref() == Some(name)
                && Some(p.session_id.as_str()) != own
                && self.host.pid_alive(p.pid)
        });
        match taken {
            Some(p) => Err(format!(
                "another live Claude session (pid {}, folder {}) is already named `{name}`; \
                 crew never renames someone else's session",
                p.pid,
                p.cwd.as_deref().unwrap_or("?")
            )),
            None => Ok(()),
        }
    }

    /// Focuses a live lead's window, refreshing its label first.
    fn focus(
        &self,
        rec: &mut LeadRecord,
        scout: &ScoutProject,
        pid: u32,
    ) -> Result<Report, String> {
        let mut out = vec![format!(
            "{}: lead is alive (pid {pid}, session {}); focusing it",
            rec.project, rec.session_id
        )];
        self.sync_label(rec, scout);
        if rec.state != LeadState::Alive || rec.pid != Some(pid) {
            rec.state = LeadState::Alive;
            rec.pid = Some(pid);
        }
        self.save(rec)?;
        if self.from_terminal() {
            self.bring_to_front(&rec.rex.session_id, &rec.rex.window_id, &rec.window_label);
        } else if let Err(e) = self
            .rex
            .focus_window(&rec.rex.session_id, &rec.rex.window_id)
        {
            out.push(format!("warning: could not focus its window: {e}"));
        }
        out.extend(self.prompt_warning(rec));
        Ok(out)
    }

    /// Renames the window when the current task changed.
    fn sync_label(&self, rec: &mut LeadRecord, scout: &ScoutProject) {
        let label = names::window_label(&rec.project, scout.current_task.as_deref());
        if label != rec.window_label
            && self
                .rex
                .rename_window(&rec.rex.session_id, &rec.rex.window_id, &label)
                .is_ok()
        {
            self.audit(
                "window.rename",
                &rec.project,
                Some(&rec.session_id),
                "ok",
                serde_json::json!({ "from": rec.window_label, "to": label }),
            );
            rec.window_label = label;
        }
    }

    /// The `--model` and `--effort` the seat's role runs with now.
    fn model_effort(&self, seat: Seat<'_>) -> Result<(String, Option<String>), String> {
        let table = seat.table();
        let role = self
            .config
            .role(seat.role())
            .ok_or_else(|| format!("crew.toml has no {table}"))?;
        let model = role
            .model
            .clone()
            .ok_or_else(|| format!("{table} has no model"))?;
        Ok((model, role.effort.clone()))
    }

    /// Writes a lead's or the manager's record.
    fn save(&self, rec: &LeadRecord) -> Result<(), String> {
        Seat::of(rec).save(&self.state, rec)
    }

    /// A warning when the rendered role prompt changed since the session
    /// started (a resumed session keeps its first prompt).
    fn prompt_warning(&self, rec: &LeadRecord) -> Option<String> {
        let seat = Seat::of(rec);
        let (role, ctx, _) = self.role_prompt(seat, &rec.dir).ok()?;
        let sha = crate::prompts::sha256_hex(&crate::prompts::render(role, &ctx));
        let (who, fresh) = match seat {
            Seat::Manager => ("manager", "beagle crew manager --fresh".to_owned()),
            Seat::Lead(p) => ("lead", format!("beagle crew lead {p} --fresh")),
        };
        (sha != rec.role_prompt_sha256).then(|| {
            format!(
                "warning: the {who} role prompt changed since this session started; it still \
                 runs the old one. `{fresh}` starts a new session with it"
            )
        })
    }
}
