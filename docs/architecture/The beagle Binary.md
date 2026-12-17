---
title: The beagle Binary
tags: [architecture, beagle, dispatch]
created: 2026-12-17
updated: 2026-12-17
---

# The beagle Binary

`beagle` is the one binary users install. Every tool in the repo ships
inside it as a subcommand: `beagle scout`, `beagle rca`, `beagle agent`,
and so on. Part of [[Architecture]]; back to [[Home]].

**Why one binary.** One install, one version, one update path
(`beagle update` or `brew upgrade`). Daemons are subcommands too, so a
service unit always runs the same binary the user runs. Before this, each
tool shipped its own binary; `beagle doctor` still looks for those old
standalone binaries on `PATH` and warns about them.

## Where the code is

| Piece | Path |
|---|---|
| Entry point and dispatch | `beagle/src/main.rs` |
| The tool registry | `beagle/src/tools.rs` |
| Words every tool shares (`help`, `version`) | `beagle/src/shared.rs` |
| Built-in commands | `beagle/src/{doctor,health,setup,events}.rs`, `beagle/src/selfupdate/`, `beagle/src/features/` |
| The serve subcommand | `beagle/serve/` (see [[beagle serve]]) |

The crate's package name is `beagle-cli`; its binary is `beagle`.

## How dispatch works

```text
beagle <first> <rest…>
   │
   ├─ no args ─────────────────────────▶ print help (off tools hidden)
   ├─ help | -h | --help [tool] ────────▶ help, or `<tool> --help`
   ├─ -V | --version | version ─────────▶ selfupdate (version, version list)
   ├─ update | doctor | setup | events | features ─▶ built-in command
   └─ <name> ─▶ tools::find(name)
                  ├─ none ─▶ "unknown command" (exit 2)
                  └─ tool ─▶ features gate ─▶ shared help/version? ─▶ (tool.run)(rest)
```

1. **Built-ins first.** `help`, `version`, `update`, `setup`, `doctor`,
   `events` and `features` are answered by the binary itself, before any
   tool lookup. A test makes sure no tool name ever shadows one.
2. **Registry lookup.** `tools.rs` holds a `TOOLS` table. Each entry is a
   `name`, a one-line `about` for `beagle help`, and a
   `run: fn(Vec<OsString>) -> ExitCode`. The table stays alphabetical (a
   test checks).
3. **The feature gate.** If the tool is turned off in `features.toml`, the
   dispatcher refuses it (or waits, for some background commands). See
   [[Feature Switches]].
4. **Shared words.** If the only argument is `help`/`-h`/`--help`, the tool
   runs with `--help`. If it is `version`/`-V`/`--version`, the binary
   prints `beagle <tool> <version>` itself: every tool's version is the
   binary's version.
5. **Hand off.** Otherwise everything after the tool's name goes to the
   tool's `run`, unchanged. Each tool keeps its own parser, flags and TUI.

## The tool contract

A tool is a library crate that exposes:

- `pub fn run(args: Vec<OsString>) -> ExitCode`, taking the arguments
  *after* its own name;
- `pub const ABOUT: &str`, one line for `beagle help`.

Adding a tool is a dependency in `beagle/Cargo.toml`, one entry in
`TOOLS`, and an entry in the feature registry (`utils/src/features/mod.rs`;
a test fails if it is missing). The tool's folder follows
[[Workspace and Crates]].

## Tools with special routing

Most entries point straight at the tool's `run`. A few need a small
wrapper in `tools.rs`, because of how their crates depend on each other:

| Tool | Why it is wrapped |
|---|---|
| `agent` | Runs agentctl under the name `beagle agent`, and stamps the binary's version into the daemon's heartbeat so `beagle doctor` can spot a stale daemon. |
| `rca` | `beagle rca agentd …` goes to rca's daemon crate; everything else to rca. The daemon depends on rca, so rca can't link it; the binary links both and routes. |
| `serve` | Passes server-mode's `snapshot` and `extend` functions in as hooks. server-mode depends on serve, so serve can't call it directly. |
| `tandem` | Runs tandem-cli "hosted" as `beagle tandem`, so its help, errors and version say `beagle tandem`. |

This is the one place cross-tool linking is allowed: the `beagle` crate
links every tool, so it can wire around dependency cycles.

## Built-in commands

| Command | What it does |
|---|---|
| `beagle update` | Updates the binary. Homebrew installs run `brew upgrade`; source builds rebuild; tarball installs download, verify the sha256 and swap atomically. Then it restarts the [[Background Services]]. See [[Install and Update]]. |
| `beagle version [list]` | Shows or picks a release. |
| `beagle doctor` | Finds old standalone binaries, checks the serve service, runs setup checks (`health.rs`), exposure checks and the firewall check. Only some problems fail the exit code. |
| `beagle setup` | Runs every tool's one-time install steps (skills, hooks, services), asking per step. It never writes files itself; each step runs a tool command. |
| `beagle events emit` | Writes one event to a spool, for tools with no crate here (see [[Push Notifications]]). |
| `beagle features` | Lists tools and turns them on or off ([[Feature Switches]]). |

## Related

- [[Workspace and Crates]]: which crates the binary links.
- [[Background Services]]: daemons that run as `beagle` subcommands.
- [[Tools]]: what each subcommand does.
- [[Release Pipeline]]: how the binary is built and published.
