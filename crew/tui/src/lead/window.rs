//! A crew session's window: opening it in the crew Rex session, waiting
//! for Claude to come up (refusing the folder-trust dialog), and the
//! environment and push guard it runs with.

use std::path::{Path, PathBuf};

use super::seat::Seat;
use super::Crew;
use crate::config::RoleName;
use crate::names;
use crate::ports::{Created, WindowSpec};
use crate::state::ClaudeBin;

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
    /// Fails (the caller closes the window) when the program exits, the
    /// folder-trust dialog shows, or the wait runs out.
    pub(super) fn wait_ready(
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

    /// Writes the push guard into `githooks/` and returns the folder.
    pub(super) fn install_guard(&self) -> Result<PathBuf, String> {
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

    /// A session's environment: crew attribution, the push guard as git's
    /// hooksPath, this crew's config (so the `beagle crew` commands it runs
    /// load the same crew.toml), `BEAGLE_BIN` (crew's own `beagle`, which
    /// its prompt also names) and the light-worker model (leads). The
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

fn shows_trust_dialog(screen: &str) -> bool {
    let lower = screen.to_lowercase();
    TRUST_MARKERS.iter().any(|m| lower.contains(m))
}

/// Crew never answers the trust dialog for the user.
pub(super) fn trust_message(dir: &Path) -> String {
    format!(
        "Claude Code has not been trusted in {} yet. Run `claude` there once and accept \
         \"trust this folder\", then run the crew command again (crew never answers \
         that dialog for you)",
        dir.display()
    )
}

/// The last lines of a screen, for an error.
pub(super) fn tail(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    lines[lines.len().saturating_sub(15)..].join("\n")
}
