---
title: Feature Switches
tags: [architecture, features, beagle]
created: 2026-12-17
updated: 2026-12-17
---

# Feature Switches

Feature switches turn whole `beagle` tools on or off. A user who never
uses, say, rca can turn it off: `beagle rca` is refused, `beagle help`
hides it, its background services stop, and the phone hides its screens
and notifications. Part of [[Architecture]]; back to [[Home]].

## The file

The list is `features.toml` in beagle's config directory
(`$XDG_CONFIG_HOME/beagle/`, see [[State on Disk]]):

```toml
[features]
rca = false
```

- Every tool is **on** unless the file says `<tool> = false`. A missing or
  empty file means everything is on.
- **Core tools** can't be turned off: `serve` and `server-mode`. A `false`
  line for them is ignored with a warning.
- The binary's own commands (`help`, `version`, `update`, `setup`,
  `doctor`, `events`, `features`) are never switches.

The registry of tools, their phone names and their dependencies lives in
`utils/src/features/mod.rs`. A tool can **need** another (crew needs
scout: turning crew on turns scout on, and scout can't go off while crew
is on) or **use** one (several tools use agent or sandbox for some
parts: turning that off only warns).

## Who reads it, who writes it

```text
                    ┌──────────── readers ─────────────┐
features.toml ──▶   │ beagle dispatcher  (refuse / hide) │
     ▲              │ beagle serve       (404 feature_off, hide push kinds) │
     │              │ beagle events emit (drop events)   │
     │              │ agentd             (skip the tool's jobs) │
     │              └────────────────────────────────────┘
     │
 beagle features on|off <tool>   ◀── the only writer, under features.lock
     ▲
     └── beagle serve runs it as a child for PUT /v1/features/{tool}
```

- **One writer.** Only `beagle features` writes the file, under a lock
  file (`features.lock`). The phone's switch goes through
  `PUT /v1/features/{tool}` on [[beagle serve]], which runs
  `beagle features on|off <tool> --json` as a child process. So the phone
  and the terminal share one code path and one lock.
- **Cheap re-reads.** serve re-parses the file only when its modification
  time or size changes, so a change on the Mac shows on the phone without a
  restart.

## What off and on do

`beagle features off <tool>`:

1. Takes the lock and plans the change (respecting needs and uses).
2. Refuses if the tool has live work (agentd runs, live sandbox runs, a
   live crew session), unless `--force`. Even with `--force` nothing is
   killed; the work is left to finish.
3. Stops the tool's background parts: uninstalls its service units through
   the tool's own commands, moves its agent skills aside, removes scout's
   hooks.
4. Records what it stopped in a per-tool file under beagle's state
   directory, then saves the switch.

`beagle features on <tool>` undoes **exactly** what `off` recorded. A
service that was never installed is never installed by `on`. Nothing is
ever deleted: skills are moved to a "parked" folder and back.

`--dry-run` shows the steps without doing them.

## The gate

When the dispatcher sees an off tool (`beagle/src/features/gate.rs`):

- A person typing the command gets the reason and how to turn it back on
  (exit 1).
- A hook that runs on every Claude Code tool call gets a quiet exit 0, so
  an off tool never adds noise to a session.
- A daemon started by launchd anyway (for example after a hand edit of the
  file) **waits** instead of exiting, because launchd's `KeepAlive` would
  restart it every few seconds. When the tool is turned on again, it
  carries on as the daemon.

## Related

- [[The beagle Binary]]: where the gate sits in dispatch.
- [[Background Services]]: the units `off` removes.
- [[serve-api]]: the `/v1/features` routes and the `feature_off` error.
- [[Tools]]: what each switchable tool is.
