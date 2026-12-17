---
title: Workspace and Crates
tags: [architecture, layout, cargo]
created: 2026-12-17
updated: 2026-12-17
---

# Workspace and Crates

The repo is one Cargo workspace plus a few separate desktop and iPhone
builds. Every tool lives in one top-level folder named after its
`beagle` subcommand. This note explains the shape and the reasons; the
rules themselves are in [[LAYOUT]]. Part of [[Architecture]]; back to
[[Home]].

## The folder rule in one picture

```text
<tool>/                 named exactly like `beagle <tool>`
  tui/                  the crate `beagle <tool>` links (TUI + CLI). Every tool has one.
  daemon/               a long-running background service (optional)
  desktop/              a Tauri desktop app (optional, own workspace)
  web/                  a website or web service (optional)
  lib/<name>/           libraries shared by this tool's own parts
  docs/ assets/ scripts/ deploy/ examples/ skills/   allowed extras
beagle/                 the beagle command itself; beagle/serve/ beside its src/
utils/                  code shared by two or more tools (Rust + Swift)
ios/                    the one Beagle iPhone app, for every tool
```

`make standards` enforces this (`scripts/ci/layout.mjs`).

## Why it is shaped this way

| Rule | Why |
|---|---|
| One folder per tool, named like its subcommand | You can find any tool's code from the command name alone. |
| One folder per runnable part (`tui/`, `daemon/`, `desktop/`, `web/`) | The kind of thing in a folder is obvious, and CI can pick the right gate. |
| No tool depends on another tool's folder | Tools stay independent; cross-tool code is forced into `utils/`. |
| Only `beagle` (and `beagle serve`) link every tool | The binary must dispatch to all of them, and serve reads every tool's store. Both also break dependency cycles (see [[The beagle Binary]]). |
| Package names don't follow folder names | Moving folders must not churn imports, `cargo -p` names or release builds. For example, rca's crate is still named `beagle`. |
| One iPhone app at `ios/`, not per tool | The phone app shows every tool on one home screen. |

## One workspace, one lockfile

The root `Cargo.toml` is the only Rust workspace for the CLI side. It has:

- **Members:** `utils`, `utils/tui`, `beagle`, `beagle/serve`, every
  tool's `tui/`, the daemons (`rca/daemon`, `agent/daemon`) and the
  libraries (`rca/lib/agent`, `tandem/lib/*`, `agent/lib/*`,
  `sandbox/lib/policy`). The list in `Cargo.toml` is the source of truth.
- **Excluded:** the Tauri desktop shells (`rca/desktop`, `tandem/desktop`,
  `agent/desktop`). Each keeps its own workspace and lockfile because the
  Tauri/Vite toolchain builds them. They path-depend on crates here.
- **`[workspace.dependencies]`:** every local crate by path, and the shared
  registry crates, so versions are set once.
- **`[workspace.lints]`:** one lint profile, copied from
  `standards/cargo-lints.toml`. It forbids `unsafe` code and denies
  `unwrap`, `expect`, `panic` and `todo` (see [[CODING_STANDARDS]]).
- **One release profile** (thin LTO, stripped) for every binary.

Why one workspace: one `Cargo.lock`, one `target/`, and one gate
(`scripts/ci/rust.sh .`). CI builds with `--locked`, so lockfile changes
must be committed with the dependency change.

Versions are per crate, not workspace-wide: each app releases on its own
version (see [[Versioning and Release Labels]]).

## Crates by tool

The package names below are the ones that matter for `cargo -p`. Check
`Cargo.toml` for the current list.

| Folder | Package(s) | Notes |
|---|---|---|
| `beagle/` | `beagle-cli` (bin `beagle`) | The dispatcher |
| `beagle/serve/` | `beagle-serve` | [[beagle serve]] |
| `utils/`, `utils/tui/` | `beagle-utils`, `beagle-tui` | [[Shared Utils]] |
| `scout/tui/` | `beagle-scout` | |
| `recap/tui/`, `standup/tui/` | `beagle-recap`, `beagle-standup` | |
| `server-mode/tui/` | `beagle-server-mode` | CLI only, macOS ([[server-mode]]) |
| `crew/tui/` | `beagle-crew` | |
| `sandbox/tui/`, `sandbox/lib/policy/` | `beagle-sandbox`, `beagle-sandbox-policy` | |
| `rca/tui/`, `rca/daemon/`, `rca/lib/agent/` | `beagle` (aliased `beagle-rca`), `beagle-agentd`, `beagle-agent` | Names predate the move |
| `tandem/tui/`, `tandem/lib/*` | `tandem-cli`, `tandem-core`, `tandem-github`, `tandem-cache`, `tandem-agents`, `tandem-tui` | `tandem-cli` is also the desktop app's sidecar |
| `agent/tui/`, `agent/daemon/`, `agent/lib/*` | `agentctl`, `agentd`, `agent-core`, `agenttop` | What `beagle agent` runs |

Watch out for confusing names: `beagle-agentd` / `beagle-agent` belong to
**rca**, while `agentd` / `agent-core` belong to **`beagle agent`**.

## Outside the Rust workspace

- **Frontends:** `rca/desktop`, `rca/web`, `tandem/desktop`,
  `agent/desktop` (pnpm only).
- **Swift:** the Beagle app (`ios/`) and the shared Swift package
  `utils/swift` (BeagleKit), gated on macOS.
- **Repo-wide folders:** `docs/`, `scripts/`, `standards/`, `packaging/`
  (Homebrew tap source), `skills/`, `.github/`.

## Related

- [[LAYOUT]]: the full rules and the history of the moves.
- [[CI Pipeline]] and [[Change Detection]]: how CI picks what to build.
- [[Coding Standards Overview]]: shared config that is never copied per app.
