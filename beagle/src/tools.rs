//! The tool registry: every `beagle <tool>` the binary knows.
//!
//! A tool is a library crate that exposes `pub fn run(args: Vec<OsString>)
//! -> ExitCode` taking the arguments AFTER its own name, and a one-line
//! `ABOUT`. Adding one is a dependency in this crate's `Cargo.toml` plus
//! one entry in [`TOOLS`]; nothing else here changes.

use std::ffi::OsString;
use std::process::ExitCode;

/// One subcommand of `beagle`.
#[derive(Debug, Clone, Copy)]
pub struct Tool {
    /// What the user types: `beagle <name> …`.
    pub name: &'static str,
    /// One line for `beagle help`.
    pub about: &'static str,
    /// Runs the tool with the arguments after its name.
    pub run: fn(Vec<OsString>) -> ExitCode,
}

/// Every registered tool, in the order `beagle help` lists them.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "agent",
        about: agentctl::ABOUT,
        run: run_agent,
    },
    Tool {
        name: "crew",
        about: crew::ABOUT,
        run: crew::run,
    },
    Tool {
        name: "digest",
        about: digest::ABOUT,
        run: digest::run,
    },
    Tool {
        name: "rca",
        about: beagle_rca::ABOUT,
        run: rca,
    },
    Tool {
        name: "recap",
        about: recap::ABOUT,
        run: recap::run,
    },
    Tool {
        name: "sandbox",
        about: sandbox::ABOUT,
        run: sandbox::run,
    },
    Tool {
        name: "scout",
        about: beagle_scout::ABOUT,
        run: beagle_scout::run,
    },
    Tool {
        name: "serve",
        about: beagle_serve::ABOUT,
        run: serve,
    },
    Tool {
        name: "server-mode",
        about: server_mode::ABOUT,
        run: server_mode::run,
    },
    Tool {
        name: "standup",
        about: standup::ABOUT,
        run: standup::run,
    },
    Tool {
        name: "tandem",
        about: tandem_cli::ABOUT,
        run: tandem,
    },
];

/// `beagle agent`: agentctl, with heartbeats from a daemon it runs naming
/// this `beagle`'s version, which `beagle doctor` compares with its own.
fn run_agent(args: Vec<OsString>) -> ExitCode {
    agent_core::daemon::set_version(env!("CARGO_PKG_VERSION"));
    agentctl::beagle::run(args)
}

/// What `beagle rca …` runs: its daemon for `agentd`, else rca itself.
#[derive(Debug, PartialEq, Eq)]
enum RcaRoute {
    /// `beagle rca agentd …`, with the arguments after `agentd`.
    Daemon(Vec<OsString>),
    /// Every other rca command, arguments unchanged.
    Rca(Vec<OsString>),
}

fn route_rca(mut args: Vec<OsString>) -> RcaRoute {
    if args.first().is_some_and(|a| a == "agentd") {
        args.remove(0);
        RcaRoute::Daemon(args)
    } else {
        RcaRoute::Rca(args)
    }
}

/// `beagle rca`: rca, plus its daemon as `beagle rca agentd run|once`. The
/// daemon depends on rca's crate, so rca can't link it itself; this binary
/// links both and routes here. `beagle rca agent install` points the
/// service at exactly this command.
fn rca(args: Vec<OsString>) -> ExitCode {
    match route_rca(args) {
        RcaRoute::Daemon(rest) => beagle_agentd::run_as("beagle rca agentd", rest),
        RcaRoute::Rca(args) => beagle_rca::run(args),
    }
}

/// `beagle tandem`: tandem-cli under the name the user typed, so its help
/// and errors say `beagle tandem`, its `update` defers to ours, and
/// `--version` prints beagle's version.
fn tandem(args: Vec<OsString>) -> ExitCode {
    tandem_cli::run_hosted("beagle tandem", env!("CARGO_PKG_VERSION"), args)
}

/// `beagle serve`, reading and extending server mode through its crate
/// (server-mode depends on serve, so this binary links the two).
fn serve(args: Vec<OsString>) -> ExitCode {
    beagle_serve::run_with_server_mode(
        args,
        beagle_serve::api::server_mode::Hooks {
            read: server_mode::snapshot,
            extend: server_mode::extend,
        },
    )
}

/// The tool called `name`, if there is one.
pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names `beagle` itself answers before looking up a tool (`main.rs`).
    const BUILTINS: &[&str] = &[
        "help", "version", "update", "setup", "doctor", "events", "features",
    ];

    #[test]
    fn tools_are_unique_sorted_and_never_shadow_a_builtin() {
        let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(names, sorted, "TOOLS stays alphabetical, no duplicates");
        for name in names {
            assert!(!BUILTINS.contains(&name), "`{name}` is a builtin");
        }
    }

    #[test]
    fn every_tool_is_a_feature_and_the_builtins_are_always_on() {
        for tool in TOOLS {
            assert!(
                beagle_utils::features::find(tool.name).is_some(),
                "{} needs an entry in beagle_utils::features::FEATURES",
                tool.name
            );
        }
        assert_eq!(BUILTINS, beagle_utils::features::ALWAYS_ON);
    }

    #[test]
    fn every_tool_is_findable() {
        for name in [
            "agent",
            "crew",
            "digest",
            "rca",
            "recap",
            "sandbox",
            "scout",
            "serve",
            "server-mode",
            "standup",
            "tandem",
        ] {
            assert!(find(name).is_some(), "{name}");
        }
        assert!(find("update").is_none());
    }

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn rca_agentd_routes_to_the_daemon_and_the_rest_to_rca() {
        assert_eq!(
            route_rca(args(&["agentd", "run"])),
            RcaRoute::Daemon(args(&["run"]))
        );
        assert_eq!(route_rca(args(&["agentd"])), RcaRoute::Daemon(Vec::new()));
        // The service manager is `agent`, not `agentd`: it stays rca's.
        assert_eq!(
            route_rca(args(&["agent", "install"])),
            RcaRoute::Rca(args(&["agent", "install"]))
        );
        assert_eq!(route_rca(Vec::new()), RcaRoute::Rca(Vec::new()));
        assert_eq!(
            route_rca(args(&["list", "agentd"])),
            RcaRoute::Rca(args(&["list", "agentd"]))
        );
    }

    #[test]
    fn the_service_commands_match_the_routes() {
        // What `beagle rca agent install` writes must reach the daemon.
        let rca_service: Vec<OsString> = beagle_rca::agentd::UNIFIED_DAEMON_ARGS[1..]
            .iter()
            .map(OsString::from)
            .collect();
        assert_eq!(beagle_rca::agentd::UNIFIED_DAEMON_ARGS[0], "rca");
        assert!(matches!(route_rca(rca_service), RcaRoute::Daemon(_)));
        assert_eq!(agentctl::beagle::PROGRAM, "beagle agent");
    }
}
