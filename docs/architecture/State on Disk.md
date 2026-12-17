---
title: State on Disk
tags: [architecture, paths, config, state]
created: 2026-12-17
updated: 2026-12-17
---

# State on Disk

beagle keeps everything in plain files in the user's home directory: no
database server and no hidden app container. This note maps where things
go and the rules that decide it. Part of [[Architecture]]; back to
[[Home]].

> Paths here are the **defaults**. The code resolves them at runtime, so
> environment variables move them. The source of truth is the code named
> in each row, not this table.

## The rules

1. **XDG base directories.** `beagle_utils::paths` ([[Shared Utils]])
   resolves `XDG_CONFIG_HOME` (default `~/.config`), `XDG_STATE_HOME`
   (default `~/.local/state`), `XDG_DATA_HOME` and `XDG_CACHE_HOME`. An
   empty variable counts as unset.
2. **Config vs state.** Things a person writes or that hold secrets go
   under config. Things the programs write as they run (spools, pids,
   cursors, logs, run folders) go under state.
3. **Per-tool override variables.** Most tools accept an env variable that
   moves their store or state dir (`BEAGLE_SCOUT_ROOT`, `AGENTD_STATE_DIR`,
   `BEAGLE_CREW_STATE`, …). The tools' own docs list them.
4. **Never through the repo layout.** Data paths, launchd labels and log
   paths are found at runtime and kept stable across repo moves ([[LAYOUT]],
   "What doesn't change").
5. **Secrets are `0600`** when they must be files, and live in the
   Keychain when they can ([[Keychain Storage]]).

## Map

```text
$XDG_CONFIG_HOME/beagle/                (~/.config/beagle)
  features.toml                         which tools are on
  serve.toml                    (0600)  pairing token, host, port, [push]
  serve/<host>.crt, <host>.key          the `tailscale cert` output
  serve/AuthKey_<id>.p8         (0600)  APNs key, if not in the Keychain
  server-mode.toml                      server-mode defaults and steps
  <tool>.toml                           per-tool config (scout, rca, recap, standup, crew, tandem, …)

$XDG_STATE_HOME/beagle/                 (~/.local/state/beagle)
  events/<tool>.jsonl                   push event spools
  serve/                                logs, devices.json (0600), push cursor, machine id
  server-mode/                          one value per file: pids, times, checks, log
  features/                             what `features off` stopped; parked skills
  sandbox/<id>/                         one run folder per sandbox run
  crew/                         (0700)  crew's leads, prompts, audit log
  agentd.sock                           rca daemon's control socket

agentd (beagle agent) keeps its own names:
  ~/.config/agentd/                     manifests/, ui.yaml, agentd.yaml
  $XDG_STATE_HOME/agentd/               state.db, heartbeat, run data
  ~/Library/Logs/agentd/                launchd logs

~/Library/LaunchAgents/*.plist          the service units
```

Tool notes for these folders: [[sandbox]], [[crew]], [[agent]], [[rca]].

## Who owns what

| Area | Resolved by |
|---|---|
| XDG dirs, `~`, stable binary path | `utils/src/paths.rs` |
| Feature switches file | `utils/src/features/` |
| Event spools | `utils/src/events.rs` |
| serve config, cert dir | `beagle/serve/src/config.rs` |
| serve state (devices, cursor, logs) | `beagle/serve/src/push/`, `beagle/serve/src/service.rs` |
| Every tool's store as serve sees it | `beagle/serve/src/stores.rs` |
| server-mode state | `server-mode/tui/src/state.rs` |
| agentd dirs | `agent/lib/core/src/paths.rs` |
| rca socket and daemon logs | `rca/tui/src/agentd/paths.rs` |
| crew state | `crew/tui/src/state.rs` |

## Tool stores

Each tool's main data (scout projects, RCAs, recaps, standups, the tandem
review queue) lives in a **store** the tool resolves: a flag first, then
an env variable, then its config file, then a default. Some stores are git
repos the user pushes; that is one reason push events go to a separate
state-dir spool instead.

[[beagle serve]] resolves every store once at startup the same way. Its
launchd agent copies the store variables from the shell that ran `beagle
serve install`, so re-run `install` after moving a store.

## Legacy locations

Some tools still read an older location when the new one is missing (for
example a pre-`beagle` scout config folder, or a server-mode session the
old standalone script started). These are read-only fallbacks; new writes
go to the paths above.

## Related

- [[Keychain Storage]]: secrets that are not files.
- [[Background Services]]: the units and their logs.
- [[Security Model]]: file modes and what never goes on disk.
