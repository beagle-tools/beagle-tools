//! A crew session's window: opening it in the crew Rex session, waiting
//! for Claude to come up (refusing the folder-trust dialog), and the
//! environment and push guard it runs with.

use std::path::{Path, PathBuf};

use super::seat::Seat;
use super::Crew;
use crate::config::RoleName;
use crate::names;
use crate::ports::{Created, WindowSpec};
use crate::repo_rules::Policy;
use crate::state::{ClaudeBin, LeadRecord};
use serde_json::json;

/// Crew's own `beagle` (absolute path) in every session it starts.
pub const BEAGLE_BIN_ENV: &str = "BEAGLE_BIN";

/// Words on Claude's folder-trust dialog. Crew never answers it.
const TRUST_MARKERS: &[&str] = &["one you trust", "trust this folder", "trust the files"];

impl Crew<'_> {
    /// The `beagle` crew's sessions are told to run: this crew's own
    /// binary by absolute path when it has a safe one, else `beagle`.
    pub fn beagle(&self) -> String {
        crate::rules::pinned_beagle(self.host.beagle_bin().as_deref())
            .unwrap_or_else(|| "beagle".to_owned())
    }

    /// Waits for `~/.claude/sessions/<pid>.json` with our session id.
    /// When Claude Code's folder-trust dialog shows, waits for the user
    /// to answer it ([`Crew::await_trust`]) or, for a caller with nobody
    /// at hand, fails at once. Fails (the caller closes the window) when
    /// the program exits or the wait runs out.
    pub(super) fn wait_ready(&self, w: &Waiting<'_>) -> Result<u32, WaitError> {
        let polls = (self.timing.ready.as_millis() / self.timing.poll.as_millis().max(1)).max(1);
        let mut screen = String::new();
        let mut asked = false;
        'wait: loop {
            for i in 0..polls {
                if self
                    .rex
                    .block_pid(w.session, &w.created.block_id)?
                    .is_none()
                {
                    return Err(WaitError::Failed(format!(
                        "claude exited at once:\n{}",
                        tail(&screen)
                    )));
                }
                let up = self
                    .host
                    .presences()
                    .into_iter()
                    .find(|p| p.session_id == w.session_id && self.host.pid_alive(p.pid));
                if up.is_some() || i % 5 == 0 || i + 1 == polls {
                    screen = self
                        .rex
                        .capture(w.session, &w.created.block_id)
                        .unwrap_or_default();
                    if shows_trust_dialog(&screen) && !asked {
                        self.await_trust(w)?;
                        asked = true;
                        continue 'wait;
                    }
                }
                if let Some(p) = up.filter(|_| !shows_trust_dialog(&screen)) {
                    return Ok(p.pid);
                }
                self.host.sleep(self.timing.poll);
            }
            return Err(WaitError::Failed(format!(
                "claude did not come up within {}s:\n{}",
                self.timing.ready.as_secs(),
                tail(&screen)
            )));
        }
    }

    /// Whether this command may wait for the user to answer Claude Code's
    /// trust prompt: someone who can click is at hand when the user or the
    /// manager (the user's chat) asked. The watcher, a sweep and leads
    /// never wait; they report.
    pub(super) fn waits_for_trust(&self) -> bool {
        matches!(self.actor, super::Actor::User | super::Actor::Manager)
    }

    /// Claude Code's trust prompt shows in `w`'s window: brings it to the
    /// front ([`Crew::bring_to_front`]), tells
    /// the user once what to click, and waits until `~/.claude.json`
    /// records the trust and the prompt is gone. Crew never sends a key
    /// to the prompt. "No, exit" (Claude exits), Ctrl-C and the timeout
    /// end the wait with [`WaitError::NeedsUser`].
    pub(super) fn await_trust(&self, w: &Waiting<'_>) -> Result<(), WaitError> {
        if !self.waits_for_trust() {
            return Err(WaitError::NeedsUser(trust_message(w.dir, w.again)));
        }
        // From a terminal, opening the window already brought it forward.
        if self.from_terminal() {
            let _ = self.rex.focus_window(w.session, &w.created.window_id);
        } else {
            self.bring_to_front(w.session, &w.created.window_id, w.label);
        }
        self.host.notify(&format!(
            "Click \"Yes, I trust this folder\" in the Rex window \"{}\" (session {}) to \
             let Claude Code work in {}; crew carries on by itself (Ctrl-C cancels)",
            w.label,
            self.rex_label,
            w.dir.display()
        ));
        self.host.catch_interrupts(true);
        let answered = self.trust_answer(w);
        self.host.catch_interrupts(false);
        answered
    }

    fn trust_answer(&self, w: &Waiting<'_>) -> Result<(), WaitError> {
        let step = self.timing.poll * 3;
        let polls = (self.timing.trust.as_millis() / step.as_millis().max(1)).max(1);
        let again = |what: String| {
            WaitError::NeedsUser(format!(
                "{what}; crew closed the window. `{}` asks again",
                w.again
            ))
        };
        for _ in 0..polls {
            if self.host.interrupted() {
                return Err(again("cancelled".to_owned()));
            }
            if self
                .rex
                .block_pid(w.session, &w.created.block_id)?
                .is_none()
            {
                return Err(WaitError::NeedsUser(format!(
                    "Claude Code exited at its trust prompt (\"No, exit\"), so {} stays \
                     untrusted; `{}` asks again",
                    w.dir.display(),
                    w.again
                )));
            }
            if self.host.folder_trusted(w.dir) {
                let screen = self
                    .rex
                    .capture(w.session, &w.created.block_id)
                    .unwrap_or_default();
                if !screen.trim().is_empty() && !shows_trust_dialog(&screen) {
                    return Ok(());
                }
            }
            self.host.sleep(step);
        }
        Err(again(format!(
            "nobody answered Claude Code's trust prompt for {} within {}s",
            w.dir.display(),
            self.timing.trust.as_secs()
        )))
    }

    /// Audits a start or resume that came up: the session, model, effort,
    /// window and pid (never the prompt's text).
    pub(super) fn audit_launch(
        &self,
        action: &str,
        rec: &LeadRecord,
        pid: u32,
        exit_code: Option<i32>,
    ) {
        let mut detail = json!({
            "pid": pid,
            "model": rec.model,
            "effort": rec.effort,
            "window": rec.window_label,
            "role_prompt_sha256": rec.role_prompt_sha256,
        });
        if action.ends_with("resume") {
            detail["exit_code"] = json!(exit_code);
        }
        self.audit(action, &rec.project, Some(&rec.session_id), "ok", detail);
    }

    /// Opens `spec` in the crew Rex session, creating the session when
    /// there is none with `spec` as its first window (the manager or a
    /// lead): no empty shell window is left beside it.
    pub(super) fn open_window(&self, spec: &mut WindowSpec) -> Result<(String, Created), String> {
        let Some(session) = self.rex.find_session(&self.rex_label)? else {
            let (id, created) = self.rex.new_session_with(&self.rex_label, spec)?;
            spec.session.clone_from(&id);
            return Ok((id, created));
        };
        spec.session.clone_from(&session);
        Ok((session, self.rex.new_window(spec)?))
    }

    /// Writes the push guard and returns its folder: `githooks/`, or for a
    /// `push-main` lead `githooks-main/<owner>/<repo>/`, whose hook also
    /// lets that repo's `main` and `master` be pushed (fast-forward only).
    pub(super) fn install_guard(
        &self,
        policy: &crate::repo_rules::Policy,
    ) -> Result<PathBuf, String> {
        let main_repo = policy
            .repo
            .as_deref()
            .filter(|_| policy.push_main())
            .and_then(|r| r.split_once('/'));
        let (dir, allow_main) = match main_repo {
            Some((owner, repo)) => (
                self.state
                    .root()
                    .join("githooks-main")
                    .join(owner)
                    .join(repo),
                vec![format!("{owner}/{repo}")],
            ),
            None => (self.state.root().join("githooks"), Vec::new()),
        };
        let body = beagle_utils::githook::hook_body(&beagle_utils::githook::PushPolicy {
            who: "beagle crew",
            protected: &[],
            refuse_force: true,
            allow_main: &allow_main,
        });
        beagle_utils::githook::install(&dir, &body)
            .map_err(|e| format!("push guard {}: {e}", dir.display()))?;
        Ok(dir)
    }

    /// A session's environment: crew attribution, the push guard as git's
    /// hooksPath, this crew's config (so the `beagle crew` commands it runs
    /// load the same crew.toml), crew's scout store, `BEAGLE_BIN` (crew's
    /// own `beagle`, which its prompt also names) and the light-worker model
    /// (leads). The
    /// manager also gets this crew's Rex session.
    pub(super) fn session_env(&self, seat: Seat<'_>, hooks: &Path) -> Vec<(String, String)> {
        let mut env = match seat {
            Seat::Manager => vec![("BEAGLE_CREW_ROLE".to_owned(), "manager".to_owned())],
            Seat::Lead(project) => vec![
                ("BEAGLE_CREW_ROLE".to_owned(), "lead".to_owned()),
                ("BEAGLE_CREW_PROJECT".to_owned(), project.to_owned()),
            ],
        };
        env.extend([
            // So `beagle crew …` in the pane uses this state folder.
            (
                crate::state::STATE_ENV.to_owned(),
                self.state.root().display().to_string(),
            ),
            ("GIT_CONFIG_COUNT".to_owned(), "1".to_owned()),
            ("GIT_CONFIG_KEY_0".to_owned(), "core.hooksPath".to_owned()),
            ("GIT_CONFIG_VALUE_0".to_owned(), hooks.display().to_string()),
            (
                crate::config::CONFIG_ENV.to_owned(),
                crate::config::expand(self.config_path)
                    .display()
                    .to_string(),
            ),
        ]);
        env.extend(names::scout_env(|k| std::env::var(k).ok()));
        let beagle = self.beagle();
        if beagle != "beagle" {
            env.push((BEAGLE_BIN_ENV.to_owned(), beagle));
        }
        if seat == Seat::Manager {
            if self.rex_label != names::REX_SESSION {
                env.push((names::REX_SESSION_ENV.to_owned(), self.rex_label.clone()));
            }
            return env;
        }
        if let Some(m) = self
            .config
            .role(RoleName::Worker)
            .and_then(|r| r.model.clone())
        {
            env.push(("CLAUDE_CODE_SUBAGENT_MODEL".to_owned(), m));
        }
        env
    }

    pub(super) fn claude_bin(&self, seat: Seat<'_>) -> Result<ClaudeBin, String> {
        let runner = self
            .config
            .runner_for(seat.role())
            .ok_or_else(|| format!("crew.toml has no runner for {}", seat.table()))?;
        let path = crate::config::expand(&runner.path);
        Ok(ClaudeBin {
            version: self.host.claude_version(&path),
            path,
        })
    }
}

pub(super) fn shows_trust_dialog(screen: &str) -> bool {
    let lower = screen.to_lowercase();
    TRUST_MARKERS.iter().any(|m| lower.contains(m))
}

/// Crew never answers the trust dialog for the user: what a caller that
/// can't wait for them (the watcher, a sweep) reports.
pub(super) fn trust_message(dir: &Path, again: &str) -> String {
    format!(
        "Claude Code hasn't been trusted in {} yet, and only you can trust it: run `{again}` \
         and click \"Yes, I trust this folder\" in the window it opens",
        dir.display()
    )
}

/// What [`Crew::wait_ready`] waits on.
pub(super) struct Waiting<'a> {
    /// The Rex session id.
    pub session: &'a str,
    /// The window and its block.
    pub created: &'a Created,
    /// The Claude session id.
    pub session_id: &'a str,
    /// The folder (real path).
    pub dir: &'a Path,
    /// The window's label, for the user.
    pub label: &'a str,
    /// The command that asks again.
    pub again: &'a str,
}

/// Why a window didn't come up.
#[derive(Debug)]
pub(super) enum WaitError {
    /// Only the user can go on (trust): the record is `stopped`, so the
    /// watcher doesn't retry.
    NeedsUser(String),
    /// Anything else: a crash the watcher may resume.
    Failed(String),
}

impl From<String> for WaitError {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

/// The last lines of a screen, for an error.
pub(super) fn tail(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    lines[lines.len().saturating_sub(15)..].join("\n")
}

// A lead's repo rules at launch (`crew/docs/design.md`, "Repo rules").
impl Crew<'_> {
    /// A seat's repo rules: the manager has none; a lead's come from its
    /// folder's `origin` and the user's rule files. `Err`: the rules folder's
    /// problems, or an origin that isn't the lead's repo (`origin_pin.rs`).
    pub(super) fn repo_policy(&self, seat: Seat<'_>, dir: &Path) -> Result<Policy, String> {
        let Seat::Lead(project) = seat else {
            return Ok(Policy::default());
        };
        let policy = crate::repo_rules::resolve(self.config, self.config_path, project, dir)
            .map_err(|p| {
                format!(
                    "repo rules in {}: {}; `beagle crew config check` lists them",
                    crate::repo_rules::dir(self.config, self.config_path).display(),
                    p.join("; ")
                )
            })?;
        self.check_origin(project, &policy)?;
        Ok(policy)
    }

    /// Audits `rules.applied` for `project`'s launch: the repo, the rule
    /// file, the mode (never the rules' text).
    pub(super) fn audit_rules(&self, project: &str, session: &str, policy: &Policy) {
        self.audit(
            "rules.applied",
            project,
            Some(session),
            "ok",
            json!({
                "repo": policy.repo,
                "file": policy.file.as_ref().map(|f| f.name.clone()),
                "mode": policy.merge.as_str(),
                "admin": policy.admin,
                "legacy_merge_on_green": policy.legacy,
            }),
        );
    }

    /// A seat's role prompt and repo rules for `dir` ([`Self::repo_policy`]).
    pub(super) fn role_prompt(
        &self,
        seat: Seat<'_>,
        dir: &Path,
    ) -> Result<(crate::prompts::Role, crate::prompts::Context, Policy), String> {
        let policy = self.repo_policy(seat, dir)?;
        let (role, ctx) = seat.prompt(self.config, dir, &self.beagle(), &policy);
        let ctx = ctx.with_manager(&names::manager_name(&self.rex_label));
        Ok((role, ctx, policy))
    }
}
