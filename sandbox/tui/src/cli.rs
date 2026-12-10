//! Arguments → [`Command`]. Pure: no filesystem, no environment.

use std::ffi::OsString;

/// What `beagle sandbox` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// `--help`, `-h`, `help`, or no arguments.
    Help,
    /// `version`, `--version`, `-V`.
    Version,
    /// `plan new <name>`.
    PlanNew {
        /// The plan name (or path), as given.
        name: OsString,
    },
    /// `plan check <file>`.
    PlanCheck {
        /// The plan file.
        file: OsString,
    },
    /// `image build [--browser]`.
    ImageBuild {
        /// Also build the browser variant on top of the base.
        browser: bool,
    },
    /// `net up <id> [<plan>]` (hidden): the network, proxy and agent pod,
    /// to check the network by hand until `run` exists.
    NetUp {
        /// The sandbox id.
        id: String,
        /// The plan whose `## Network` hosts to allow, if any.
        plan: Option<OsString>,
    },
    /// `net down <id>` (hidden): removes what `net up` made.
    NetDown {
        /// The sandbox id.
        id: String,
    },
}

/// Parses the arguments after `sandbox`.
pub(crate) fn parse(args: Vec<OsString>) -> Result<Command, String> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => Ok(Command::Help),
        ["version" | "--version" | "-V"] => Ok(Command::Version),
        ["plan", "new", name] if !name.starts_with('-') => {
            Ok(Command::PlanNew { name: third(args) })
        }
        ["plan", "check", file] if !file.starts_with('-') => {
            Ok(Command::PlanCheck { file: third(args) })
        }
        ["image", "build"] => Ok(Command::ImageBuild { browser: false }),
        ["image", "build", "--browser"] => Ok(Command::ImageBuild { browser: true }),
        ["net", "up", id] if !id.starts_with('-') => Ok(Command::NetUp {
            id: (*id).to_owned(),
            plan: None,
        }),
        ["net", "up", id, plan] if !id.starts_with('-') && !plan.starts_with('-') => {
            Ok(Command::NetUp {
                id: (*id).to_owned(),
                plan: args.into_iter().nth(3),
            })
        }
        ["net", "down", id] if !id.starts_with('-') => Ok(Command::NetDown {
            id: (*id).to_owned(),
        }),
        ["net", ..] => Err(format!(
            "net: expected `up <id> [<plan>]` or `down <id>`, got `{}`",
            words[1..].join(" ")
        )),
        ["image", ..] => Err(format!(
            "image: expected `build` or `build --browser`, got `{}`",
            words[1..].join(" ")
        )),
        ["plan", "new"] => {
            Err("plan new: give the plan a name, e.g. `plan new fix-retry`".to_owned())
        }
        ["plan", "check"] => {
            Err("plan check: give the plan file, e.g. `plan check fix-retry.md`".to_owned())
        }
        ["plan", ..] => Err(format!(
            "plan: expected `new <name>` or `check <file>`, got `{}`",
            words[1..].join(" ")
        )),
        [other, ..] => Err(format!("unknown command `{other}`")),
    }
}

/// The third argument, unchanged (a path need not be UTF-8).
fn third(args: Vec<OsString>) -> OsString {
    args.into_iter().nth(2).unwrap_or_default()
}
