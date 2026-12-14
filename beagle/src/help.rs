//! `beagle help`: the tools that are on, the binary's own commands, and
//! one line naming any tool that is turned off.

use std::fmt::Write as _;

use beagle_utils::features::Switches;

use crate::features::gate;
use crate::tools;

/// The whole `beagle help` text under `switches`.
#[must_use]
pub fn text(switches: &Switches) -> String {
    let mut out = format!(
        "beagle {} — developer tools for the terminal\n\n\
         Usage: beagle <tool> [args…]\n\nTools:\n",
        env!("CARGO_PKG_VERSION")
    );
    let on: Vec<&tools::Tool> = tools::TOOLS
        .iter()
        .filter(|t| switches.is_on(t.name))
        .collect();
    let width = on.iter().map(|t| t.name.len()).max().unwrap_or(0);
    for t in on {
        // Writing to a String can't fail.
        let _ = writeln!(out, "  {:width$}  {}", t.name, t.about);
    }
    if let Some(line) = gate::off_line(switches) {
        let _ = writeln!(out, "\n{line}");
    }
    out.push_str(
        "\nThis binary:
  help [tool]          this list, or a tool's own help
  version [list]       print the version, or browse releases to install one
  update [--check]     update to the latest release (--version X.Y.Z for any)
  setup [--yes]        run every tool's one-time install steps (skills, hooks, store)
  doctor               check the setup, and find old binaries this one replaces
  events emit …        write a phone-notification event (e.g. from a Rex hook)
  features [on|off …]  list the tools, or turn whole tools on or off
",
    );
    out
}
