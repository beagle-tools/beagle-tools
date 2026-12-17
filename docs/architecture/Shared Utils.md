---
title: Shared Utils
tags: [architecture, utils, shared]
created: 2026-12-17
updated: 2026-12-17
---

# Shared Utils

`utils/` holds the code that two or more tools share. Tools may not depend
on each other's folders (see [[Workspace and Crates]]), so anything a
second tool needs moves here. Part of [[Architecture]]; back to [[Home]].

There are three packages:

| Package | Path | What it is |
|---|---|---|
| `beagle-utils` | `utils/src/` | Std-first Rust helpers: paths, processes, Keychain, events, updates, security guards |
| `beagle-tui` | `utils/tui/src/` | Terminal-UI pieces on `ratatui`: markdown/ANSI rendering, a scrolling document pane, widgets, live reload, clipboard, the release picker |
| BeagleKit | `utils/swift/` | The Swift package the iPhone app shares: API client, pairing, push, UI pieces |

The rule: **only code used by two or more tools belongs here**, and
tool-specific error types stay in the tools.

## beagle-utils modules

Most modules are std-only. Heavier ones sit behind Cargo features, so a
tool pulls in only what it uses (see `utils/src/lib.rs`).

### Paths and files

| Module | What it does |
|---|---|
| `paths` | Home dir, XDG base dirs (`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, …), `~` expansion. Empty variables count as unset. `stable_exe` turns a Homebrew Cellar path into the stable `<prefix>/bin` path, so service units survive upgrades. See [[State on Disk]]. |
| `fs` | Crash-safe (atomic) file writes and optional reads. |
| `text`, `duration`, `shell` | String truncation and slugs, human durations, POSIX shell quoting. |

### Processes

| Module | What it does |
|---|---|
| `process` | Augments `PATH` so a GUI- or launchd-started process finds Homebrew tools, and `output_with_timeout`, the bounded replacement for `Command::output`. Every non-interactive child goes through a timeout, so a hung `gh` or `git` can't freeze a TUI or wedge a daemon. |
| `gh` (feature) | One bounded way to run the GitHub CLI and read a PR's state. |
| `binwatch` | Notices that the binary a daemon was started from was upgraded under it. See below. |
| `notify` | Desktop notification helpers. |

### Secrets and safety

| Module | What it does |
|---|---|
| `keychain` (feature) | The macOS Keychain as a small secret store, written through `/usr/bin/security`. See [[Keychain Storage]]. |
| `agent_env` | Strips GitHub write access from an agent child process. See [[Security Model]]. |
| `claude_tools` | Claude Code's allow/deny tool rules, shared by `beagle agent` and `beagle crew`. |
| `githook` | A git hook dispatcher used as `core.hooksPath` for agent sessions: no push to main, and for crew leads no force push or branch delete. |
| `exposure` | Checks what a serving Mac exposes beyond itself and its tailnet. See [[Tailscale and Networking]]. |
| `firewall` | Checks whether the macOS application firewall lets connections reach `beagle serve`. |

### Cross-tool plumbing

| Module | What it does |
|---|---|
| `events` (feature) | The event spool record format and append. See [[Push Notifications]]. |
| `features` (feature) | The feature registry and `features.toml` reader. See [[Feature Switches]]. |
| `update` (feature) | Self-update against GitHub releases: list versions, download, verify sha256, atomic swap. It shells out to `curl`, `shasum` and `tar`, so no HTTP stack is linked. See [[Install and Update]]. |
| `log` (feature) | Tracing setup. |

## binwatch: surviving upgrades

Homebrew installs each version in its own Cellar folder, relinks
`<prefix>/bin/beagle` and deletes the old folder. A daemon started before
the upgrade keeps running old code from a deleted file.

```text
started as <prefix>/bin/beagle ─▶ Cellar/beagle/<old>/bin/beagle   (stamp: path, size, mtime)
   brew upgrade ─▶ link now ─▶ Cellar/beagle/<new>/bin/beagle      (differs)
   ─▶ daemon exits (75) or restarts itself ─▶ launchd starts the new binary
```

A `Watch` re-checks every 30 seconds. `beagle serve`, agentd and the rca
daemon use it. Exit code 75 (`EX_TEMPFAIL`) is non-zero on purpose, so a
service manager that restarts on failure starts the new binary. Details
per service are in [[Background Services]].

## Related

- [[CODING_STANDARDS]]: the shared standards these helpers follow.
- `utils/README.md`: the package's own guide.
