---
title: Background Services
tags: [architecture, launchd, daemons]
created: 2026-12-17
updated: 2026-12-17
---

# Background Services

A few `beagle` parts run all the time in the background: the phone API,
two agent schedulers and crew's watcher. On macOS each is a **launchd user
agent** (a plist in `~/Library/LaunchAgents/`). Every one of them runs the
same `beagle` binary as a subcommand, never a separate program. Part of
[[Architecture]]; back to [[Home]].

## The services

| Service | Installed by | Runs | launchd label | Restart policy |
|---|---|---|---|---|
| Phone API | `beagle serve install` (or [[server-mode]]) | `beagle serve` | `com.beagle.serve` | `KeepAlive`, throttled |
| Agent scheduler (agentd) | `beagle agent daemon install` | `beagle agent daemon run` | `com.agentd.daemon` | `KeepAlive` on crash |
| rca agent daemon | `beagle rca agent install` | `beagle rca agentd run` | `com.beagle.agentd` | `KeepAlive` |
| crew watcher | `beagle crew watch install` | `beagle crew watch` | `com.beagle.crew.watch` | `KeepAlive`, throttled |

`beagle setup` offers to install these, and `beagle doctor` reports their
health. [[Feature Switches]] uninstall a tool's service when the tool is
turned off and reinstall it when it comes back.

Watch the names: `com.agentd.daemon` is **`beagle agent`'s** scheduler;
`com.beagle.agentd` is **rca's** daemon. The labels predate the repo's
current layout and are kept so existing installs keep working (see
[[LAYOUT]], "What doesn't change").

### Platforms

- serve, agentd and the crew watcher are macOS-only services.
- The rca daemon installs as a launchd agent on macOS and a
  `systemd --user` unit on Linux.
- Everything can also run in the foreground for testing.

## What each one is for

```text
 launchd (user session)
   ├─ com.beagle.serve       ─▶ HTTPS API on the Tailscale IP + push thread
   ├─ com.agentd.daemon      ─▶ tick: reconcile manifests, schedule cron runs,
   │                             spawn runs in tmux, watch them
   ├─ com.beagle.agentd      ─▶ rca's agent engine, control over a Unix socket
   └─ com.beagle.crew.watch  ─▶ crew's watcher, ticking about once a second
```

The tools behind them: [[beagle serve]], [[agent]], [[rca]], [[crew]].

- **agentd** is safe to kill: runs live on in their tmux sessions, and a
  startup pass finalizes anything that finished while it was down. It
  writes a heartbeat file every tick, and every UI reads that to say
  running / stalled / stopped. The heartbeat also carries the binary's
  version, so `beagle doctor` can spot a daemon still on old code.
- **The rca daemon** serves a control socket that the rca TUI and desktop
  app use. See [[Tailscale and Networking]] for what listens where.

## Stable paths in units

Homebrew runs a binary from a versioned Cellar folder that the next
upgrade deletes. A unit pointing there would break. So every install
command writes the **stable** path (`<prefix>/bin/beagle`) into the plist,
using `beagle_utils::paths::stable_exe` ([[Shared Utils]]).

## Restart on upgrade

After an upgrade, an old daemon keeps running the old code from a deleted
file. That matters: the old agentd refuses manifests that use newer
fields, and the macOS firewall (which allows connections per binary) drops
every connection to an old `beagle serve`. Two mechanisms cover it:

```text
beagle update ──▶ new binary in place
   └─▶ restart_services(): agentd, rca daemon, serve — each only if loaded

brew upgrade (no beagle update involved)
   └─▶ binwatch, every ~30 s inside each daemon:
         serve       ─▶ exit 75 ─▶ launchd KeepAlive starts the new binary
         rca daemon  ─▶ exit 75 ─▶ launchd / systemd restarts it
         agentd      ─▶ between ticks, starts `daemon restart` in a tmux session
                        (bootout + bootstrap; a plain relaunch can fail after an
                        upgrade), then waits to be stopped
```

1. **`beagle update`** restarts each loaded service onto the new binary
   right away (`beagle/src/selfupdate/mod.rs`), and offers to refresh the
   bundled agent skills.
2. **binwatch** (`utils/src/binwatch.rs`) catches upgrades done any other
   way. Each daemon stamps the file it was started from (resolved path,
   size, mtime) and compares it periodically. Exit code 75
   (`EX_TEMPFAIL`) is non-zero on purpose, so the service manager restarts
   it.

> ⚠️ NEEDS VERIFICATION: the crew watcher (`com.beagle.crew.watch`) is not
> in `beagle update`'s restart list and does not appear to use binwatch.
> It may keep running old code after an upgrade until it is restarted.

## Logs

Each service logs to files named in its plist: serve under its folder in
beagle's state directory, agentd under `~/Library/Logs/agentd/`, the rca
daemon and crew watcher under their own state folders. See [[State on Disk]]. serve's first log lines name the store each tool resolved to.

## Related

- [[server-mode]]: starts serve only for a timed session.
- [[Install and Update]]: how `beagle update` and Homebrew install the binary.
- [[The beagle Binary]]: daemons as subcommands.
