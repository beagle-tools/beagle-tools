//! Who runs a crew command, and what only the user may do before anything
//! is loaded (`crew/docs/design.md`, "What the deny rules can't catch").

use crate::cli::Command;
use crate::{killswitch_cli, lead, state, system};

/// Who runs this command: `BEAGLE_CREW_ROLE`, narrowed by the crew
/// sessions among its parent processes ([`lead::caller_actor`]).
pub(crate) fn caller() -> lead::Actor {
    let claimed = lead::Actor::from_env();
    state::StateDir::default_root().map_or(claimed, |root| {
        lead::caller_actor(&state::StateDir::new(root), &system::RealHost, claimed)
    })
}

/// What only the user may do, checked before anything is loaded:
/// picking another crew.toml (`--config` on any command but `config
/// check`: its runner path and rules would be run), and running or
/// installing the watcher (it resumes leads), and the watcher's own
/// `refresh`. Crew sessions get their
/// crew.toml from crew (`BEAGLE_CREW_CONFIG`). Refusals are audited as
/// `limit.refused` in `state` (none when there is no state folder).
pub(crate) fn authorize(
    command: &Command,
    actor: lead::Actor,
    state: Option<&state::StateDir>,
) -> Result<(), String> {
    let config = crate::config::default_path();
    authorize_with(command, actor, state, &system::RealHost, config.as_deref())
}

/// [`authorize`] with the caller's `host` (its parent processes) and the
/// crew.toml `env_config` the command would load without `--config`
/// (`BEAGLE_CREW_CONFIG`, else the default): a crew session may use only
/// the one crew recorded at its launch ([`lead::caller::wrong_config`]).
pub(crate) fn authorize_with(
    command: &Command,
    actor: lead::Actor,
    state: Option<&state::StateDir>,
    host: &dyn crate::ports::Host,
    env_config: Option<&std::path::Path>,
) -> Result<(), String> {
    use lead::Actor;
    if actor == Actor::User {
        return Ok(());
    }
    if let Some(state) = state {
        if let Some(e) = lead::caller::wrong_config(state, host, env_config) {
            killswitch_cli::audit_refused(state, actor, "BEAGLE_CREW_CONFIG");
            return Err(e);
        }
    }
    let config = match command {
        Command::Status { config, .. }
        | Command::Manager { config, .. }
        | Command::StopAll { config, .. }
        | Command::Unstop { config }
        | Command::Start { config, .. }
        | Command::Lead { config, .. }
        | Command::Stop { config, .. }
        | Command::Sweep { config, .. }
        | Command::Rules(crate::repo_rules::cli::Args { config, .. })
        | Command::WatchInstall { config }
        | Command::Setup(crate::setup::Args { config, .. })
        | Command::Project(crate::project_cli::Args { config, .. })
        | Command::Watch { config } => config.is_some(),
        _ => false,
    };
    let watcher_only = matches!(
        command,
        Command::Watch { .. } | Command::Sweep { .. } | Command::Refresh { .. }
    ) && matches!(actor, Actor::Lead | Actor::Manager);
    let service = matches!(
        command,
        Command::WatchInstall { .. }
            | Command::WatchUninstall
            | Command::Setup(crate::setup::Args { check: false, .. })
    );
    let verb = if config {
        "--config"
    } else if watcher_only || service {
        "watch"
    } else {
        return Ok(());
    };
    if let Some(state) = state {
        killswitch_cli::audit_refused(state, actor, verb);
    }
    Err(if config {
        format!(
            "only the user picks another crew.toml (--config); a {} uses the one crew gave it",
            actor.as_str()
        )
    } else {
        format!(
            "only the user runs, installs or removes crew's watcher, or does its work \
             (`sweep`, `refresh`); a {} may not",
            actor.as_str()
        )
    })
}
