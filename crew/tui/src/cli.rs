//! Arguments → [`Command`]. Pure: no filesystem, no environment.

use std::ffi::OsString;

/// What `beagle crew` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// `--help`, `-h`, `help`.
    Help,
    /// No arguments: the TUI on a terminal, else the status table.
    Tui,
    /// `status`, or `[status] --json`: where every open project stands
    /// and what waits on the user.
    Status {
        /// `--json`: for the manager.
        json: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `manager [--fresh | --stop] [--config P]`: open, focus or resume
    /// the manager, or stop it.
    Manager {
        /// `--fresh`: a new session instead of a resume.
        fresh: bool,
        /// `--stop`: stop it.
        stop: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `version`, `--version`, `-V`.
    Version,
    /// `config check [--config PATH]`.
    ConfigCheck {
        /// `--config`, else the default path.
        config: Option<OsString>,
    },
    /// `rules [<project>] [--config P]`: each lead's repo rules.
    Rules(crate::repo_rules::cli::Args),
    /// `start <project> [--dir D] [--config P]`.
    Start {
        /// The scout project.
        project: String,
        /// `--dir`: the folder, over `[projects.<slug>] dir`.
        dir: Option<OsString>,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `lead <project> [--fresh] [--config P]`.
    Lead {
        /// The scout project.
        project: String,
        /// `--fresh`: a new session instead of a resume.
        fresh: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `stop <project> [--now] [--config P]`.
    Stop {
        /// The scout project.
        project: String,
        /// `--now`: skip the handoff request.
        now: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `stop --all [--yes] [--config P]`: the kill switch.
    StopAll {
        /// `--yes`: don't ask.
        yes: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `unstop [--config P]`: clear STOP.
    Unstop {
        /// `--config`.
        config: Option<OsString>,
    },
    /// `audit [--since DUR] [--project P] [--json]`.
    Audit {
        /// Only the last this many seconds.
        since: Option<u64>,
        /// Only this project.
        project: Option<String>,
        /// JSON lines as stored.
        json: bool,
    },
    /// `ready <project>`: the lead's handoff is written.
    Ready {
        /// The scout project.
        project: String,
    },
    /// `sweep [--dry-run] [--json] [--config P]`.
    Sweep {
        /// Report only.
        dry_run: bool,
        /// The report as JSON.
        json: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `watch [--config P]`: the long-running watcher.
    Watch {
        /// `--config`.
        config: Option<OsString>,
    },
    /// `watch install [--config P]`.
    WatchInstall {
        /// `--config`, passed on to the agent.
        config: Option<OsString>,
    },
    /// `watch uninstall`.
    WatchUninstall,
    /// `watch status`.
    WatchStatus,
    /// `worker run|resume …`: a lead's sandboxed workers.
    Worker(crate::worker::cli::Worker),
    /// `setup [--check]`: check (and fix) everything before the first run.
    Setup(crate::setup::Args),
    /// `brain write|ls|show …`: a lead's brain writes and reads.
    Brain(crate::brain::cli::Brain),
    /// `skill install|status`: the `/crew` skill in `~/.claude/skills`.
    Skill(crate::skill::Skill),
}

/// Parses the arguments after `crew`.
pub(crate) fn parse(args: Vec<OsString>) -> Result<Command, String> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match words
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["help" | "--help" | "-h"] => Ok(Command::Help),
        ["version" | "--version" | "-V"] => Ok(Command::Version),
        [] => Ok(Command::Tui),
        ["status", ..] => status(&args[1..]),
        [first, ..] if first.starts_with("--") => status(&args),
        ["manager", ..] => manager(&args[1..]),
        ["config", "check", ..] => Ok(Command::ConfigCheck {
            config: config_flag(args.into_iter().skip(2))?,
        }),
        ["config", other, ..] => Err(format!(
            "config: unknown command `{other}`; try `config check`"
        )),
        ["config"] => Err("config: expected `config check`".to_owned()),
        ["rules", ..] => crate::repo_rules::cli::parse(&args[1..]),
        ["stop", rest @ ..] if rest.contains(&"--all") => stop_all(&args[1..]),
        [verb @ ("start" | "lead" | "stop" | "ready"), ..] => lifecycle(verb, &args[1..]),
        ["unstop", ..] => Ok(Command::Unstop {
            config: flags_with_config("unstop", &args[1..], &mut [])?,
        }),
        ["audit", ..] => audit(&args[1..]),
        ["sweep", ..] => sweep(&args[1..]),
        ["setup", ..] => crate::setup::parse(&args[1..]),
        ["worker", ..] => crate::worker::cli::parse(&args[1..]),
        ["brain", ..] => crate::brain::cli::parse(&args[1..]),
        ["skill", ..] => crate::skill::parse(&args[1..]),
        ["watch", "uninstall"] => Ok(Command::WatchUninstall),
        ["watch", "status"] => Ok(Command::WatchStatus),
        ["watch", "install", ..] => Ok(Command::WatchInstall {
            config: flags_with_config("watch install", &args[2..], &mut [])?,
        }),
        ["watch", ..] => Ok(Command::Watch {
            config: flags_with_config("watch", &args[1..], &mut [])?,
        }),
        [other, ..] => Err(format!("unknown command `{other}`")),
    }
}

/// `[status] [--json] [--config P]`.
fn status(rest: &[OsString]) -> Result<Command, String> {
    let (mut json, mut config) = (false, None);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "--json" => json = true,
            "--config" => {
                let v = it.next().cloned().ok_or("--config: needs a value")?;
                set_once(&mut config, v, "--config")?;
            }
            t if t.starts_with("--config=") => {
                set_once(&mut config, OsString::from(&t[9..]), "--config")?;
            }
            t => return Err(format!("status: unexpected `{t}`")),
        }
    }
    Ok(Command::Status { json, config })
}

/// `stop --all [--yes] [--config P]`.
fn stop_all(rest: &[OsString]) -> Result<Command, String> {
    let (mut all, mut yes) = (false, false);
    let config = flags_with_config(
        "stop --all",
        rest,
        &mut [("--all", &mut all), ("--yes", &mut yes)],
    )?;
    Ok(Command::StopAll { yes, config })
}

/// `audit [--since DUR] [--project P] [--json]`.
fn audit(rest: &[OsString]) -> Result<Command, String> {
    let (mut since, mut project, mut json) = (None, None, false);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        let (flag, inline) = match text.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (text.clone(), None),
        };
        let mut value = |flag: &str| -> Result<String, String> {
            inline.clone().map_or_else(
                || {
                    it.next()
                        .map(|v| v.to_string_lossy().into_owned())
                        .ok_or(format!("{flag}: needs a value"))
                },
                Ok,
            )
        };
        match flag.as_str() {
            "--json" => json = true,
            "--since" => {
                let v = value("--since")?;
                let days = v
                    .strip_suffix('d')
                    .and_then(|n| n.parse::<u64>().ok())
                    .and_then(|n| n.checked_mul(86_400));
                let secs = days
                    .or_else(|| crate::config::parse_duration(&v))
                    .ok_or(format!("--since: `{v}` is not a duration like 30m, 2h, 1d"))?;
                since = Some(secs);
            }
            "--project" => project = Some(value("--project")?),
            t => return Err(format!("audit: unexpected `{t}`")),
        }
    }
    Ok(Command::Audit {
        since,
        project,
        json,
    })
}

/// `manager [--fresh | --stop] [--config P]`.
fn manager(rest: &[OsString]) -> Result<Command, String> {
    let (mut fresh, mut stop, mut config) = (false, false, None);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "--fresh" => fresh = true,
            "--stop" => stop = true,
            "--config" => {
                let v = it.next().cloned().ok_or("--config: needs a value")?;
                set_once(&mut config, v, "--config")?;
            }
            t if t.starts_with("--config=") => {
                set_once(&mut config, OsString::from(&t[9..]), "--config")?;
            }
            t => return Err(format!("manager: unexpected `{t}`")),
        }
    }
    if fresh && stop {
        return Err("manager: --fresh and --stop don't go together".to_owned());
    }
    Ok(Command::Manager {
        fresh,
        stop,
        config,
    })
}

/// `--config PATH` / `--config=PATH`, at most once; nothing else.
fn config_flag(rest: impl Iterator<Item = OsString>) -> Result<Option<OsString>, String> {
    let mut config = None;
    let mut it = rest;
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        let value = if text == "--config" {
            it.next()
                .ok_or("--config: give the file, e.g. --config ./crew.toml")?
        } else if let Some(v) = text.strip_prefix("--config=") {
            OsString::from(v)
        } else {
            return Err(format!("config check: unexpected `{text}`"));
        };
        if config.replace(value).is_some() {
            return Err("--config: given twice".to_owned());
        }
    }
    Ok(config)
}

/// `start|lead|stop|ready <project>` and their flags.
fn lifecycle(verb: &str, rest: &[OsString]) -> Result<Command, String> {
    let mut project = None;
    let (mut dir, mut config, mut fresh, mut now) = (None, None, false, false);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        let mut value = |flag: &str| -> Result<OsString, String> {
            match text.strip_prefix(&format!("{flag}=")) {
                Some(v) => Ok(OsString::from(v)),
                None => it.next().cloned().ok_or(format!("{flag}: needs a value")),
            }
        };
        match (verb, text.as_ref()) {
            (_, t) if t == "--config" || t.starts_with("--config=") => {
                if verb == "ready" {
                    return Err("ready: takes no --config".to_owned());
                }
                set_once(&mut config, value("--config")?, "--config")?;
            }
            ("start", t) if t == "--dir" || t.starts_with("--dir=") => {
                set_once(&mut dir, value("--dir")?, "--dir")?;
            }
            ("lead", "--fresh") => fresh = true,
            ("stop", "--now") => now = true,
            (_, t) if t.starts_with('-') => return Err(format!("{verb}: unknown flag `{t}`")),
            (_, t) => {
                if project.replace(t.to_owned()).is_some() {
                    return Err(format!("{verb}: give one project"));
                }
            }
        }
    }
    let project = project.ok_or(format!(
        "{verb}: give the scout project, e.g. `{verb} alpha`"
    ))?;
    Ok(match verb {
        "start" => Command::Start {
            project,
            dir,
            config,
        },
        "lead" => Command::Lead {
            project,
            fresh,
            config,
        },
        "stop" => Command::Stop {
            project,
            now,
            config,
        },
        _ => Command::Ready { project },
    })
}

/// `sweep [--dry-run] [--json] [--config P]`.
fn sweep(rest: &[OsString]) -> Result<Command, String> {
    let (mut dry_run, mut json) = (false, false);
    let config = flags_with_config(
        "sweep",
        rest,
        &mut [("--dry-run", &mut dry_run), ("--json", &mut json)],
    )?;
    Ok(Command::Sweep {
        dry_run,
        json,
        config,
    })
}

/// `--config P` plus the boolean `switches`; nothing else.
pub(crate) fn flags_with_config(
    verb: &str,
    rest: &[OsString],
    switches: &mut [(&str, &mut bool)],
) -> Result<Option<OsString>, String> {
    let mut config = None;
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        if text == "--config" {
            let v = it.next().ok_or("--config: needs a value")?.clone();
            set_once(&mut config, v, "--config")?;
        } else if let Some(v) = text.strip_prefix("--config=") {
            set_once(&mut config, OsString::from(v), "--config")?;
        } else if let Some((_, on)) = switches.iter_mut().find(|(name, _)| *name == text) {
            **on = true;
        } else {
            return Err(format!("{verb}: unexpected `{text}`"));
        }
    }
    Ok(config)
}

fn set_once(slot: &mut Option<OsString>, value: OsString, flag: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(format!("{flag}: given twice"));
    }
    Ok(())
}
