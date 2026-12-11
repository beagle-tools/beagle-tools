//! Arguments → [`Command`]. Pure: no filesystem, no environment.

use std::ffi::OsString;

/// What `beagle crew` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// `--help`, `-h`, `help`, or no arguments.
    Help,
    /// `version`, `--version`, `-V`.
    Version,
    /// `config check [--config PATH]`.
    ConfigCheck {
        /// `--config`, else the default path.
        config: Option<OsString>,
    },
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
        [] | ["help" | "--help" | "-h"] => Ok(Command::Help),
        ["version" | "--version" | "-V"] => Ok(Command::Version),
        ["config", "check", ..] => Ok(Command::ConfigCheck {
            config: config_flag(args.into_iter().skip(2))?,
        }),
        ["config", other, ..] => Err(format!(
            "config: unknown command `{other}`; try `config check`"
        )),
        ["config"] => Err("config: expected `config check`".to_owned()),
        [other, ..] => Err(format!("unknown command `{other}`")),
    }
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
