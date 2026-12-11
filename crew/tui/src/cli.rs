//! Arguments → [`Command`]. Pure: no filesystem, no environment.

use std::ffi::OsString;

/// What `beagle crew` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// `--help`, `-h`, `help`.
    Help,
    /// No arguments, `status`, or `[status] --json`: where every open
    /// project stands and what waits on the user.
    Status {
        /// `--json`: for the manager.
        json: bool,
        /// `--config`.
        config: Option<OsString>,
    },
    /// `manager [--fresh] [--config P]`: open, focus or resume the manager.
    Manager {
        /// `--fresh`: a new session instead of a resume.
        fresh: bool,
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
        [] => Ok(Command::Status {
            json: false,
            config: None,
        }),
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
        [verb @ ("start" | "lead" | "stop" | "ready"), ..] => lifecycle(verb, &args[1..]),
        ["sweep", ..] => sweep(&args[1..]),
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

/// `manager [--fresh] [--config P]`.
fn manager(rest: &[OsString]) -> Result<Command, String> {
    let (mut fresh, mut config) = (false, None);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "--fresh" => fresh = true,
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
    Ok(Command::Manager { fresh, config })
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
fn flags_with_config(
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
