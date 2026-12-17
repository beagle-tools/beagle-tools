---
title: Services on Upgrade
tags: [devops, update, launchd, services]
created: 2026-12-17
updated: 2026-12-17
---

# Services on Upgrade

`beagle` is not only a command you run; it also runs as long-lived
background services under launchd. When a new release is installed, those
processes are still running the old code. This note explains how each one
moves onto the new binary. Hub: [[DevOps]]. Home: [[Home]].

For what the services are and how they are installed, see
[[Background Services]].

## The problem

```
 started as /opt/homebrew/bin/beagle --> Cellar/beagle/1.0.0/bin/beagle
 brew upgrade: relink              --> Cellar/beagle/1.1.0/bin/beagle
                                       (1.0.0 folder deleted)
 the running daemon keeps executing the deleted 1.0.0 file
```

Running old code is not just stale. It breaks things:

- **`beagle serve`**: the macOS firewall allows connections per program.
  The old process's file is gone, and the firewall drops every connection
  to it, so the phone times out.
- **agentd**: old code refuses job manifests that use newer fields
  (`deny_unknown_fields`), so every tick fails.

## Two mechanisms

Services move by two independent paths. Either is enough.

### 1. `beagle update` restarts them at once

After a successful update (tarball swap or `brew upgrade` run by
`beagle update`), `restart_services()` in `beagle/src/selfupdate/mod.rs`
restarts each service that is loaded:

| Service | launchd label | Restart |
| --- | --- | --- |
| agentd (`beagle agent daemon`) | `com.agentd.daemon` | `restart_daemon_if_loaded` in the agent crate |
| rca agent (`beagle rca agentd`) | `com.beagle.agentd` | `launchctl` restart if loaded (systemd `--user` on Linux) |
| `beagle serve` (macOS only) | `com.beagle.serve` | `launchctl kickstart -k` if loaded |
| crew's watcher (`beagle crew watch`, macOS only) | `com.beagle.crew.watch` | `launchctl kickstart -k` if loaded |

Failures are printed and never fail the update; the second mechanism
covers them.

### 2. Each daemon watches its own binary

A plain `brew upgrade` does not run any beagle code, so each daemon also
checks for itself. `utils/src/binwatch.rs` stamps the binary a process was
started as (resolved path, size, modification time) and compares it every
30 seconds.

```
 every 30s: stamp(now) == stamp(at start)?
   yes --> keep going
   no  --> the binary changed
            |
            +-- beagle serve ---> exit 75; launchd KeepAlive starts the new one
            +-- crew watcher ---> exit 75; launchd KeepAlive starts the new one,
            |                     which tells the manager once that sessions need --fresh
            +-- rca agentd -----> between ticks: exit 75; launchd restarts it
            +-- agentd ---------> between ticks:
                                   under launchd: hand off to a tmux session
                                     `agentd-upgrade` that runs
                                     `<ctl> daemon restart` (bootout + bootstrap)
                                   otherwise: exit 75
```

Exit code 75 (`EX_TEMPFAIL`) is non-zero on purpose, so a service manager
that restarts on failure starts it again.

Why agentd re-registers instead of just exiting: after an upgrade, a plain
relaunch of its unit can fail with `EX_CONFIG` (78), while bootout plus
bootstrap works. The restart runs in tmux so that stopping the old daemon
does not kill the restart itself. If nothing stops the old daemon within
two minutes, it goes back to work and tries again later. Source:
`agent/daemon/src/upgrade.rs`.

The daemons only exit **between** ticks, so a running job is never cut
short. Agent runs live in tmux anyway.

## In practice

- `beagle update`: services restart within seconds, printed as they go.
- `brew upgrade beagle`: services move by themselves within about a minute.
- A daemon started by hand (not under launchd) exits and prints that you
  should run it again.
- `beagle doctor` warns while agentd still runs an old version.

## The firewall still needs a click

Restarting `beagle serve` onto the new binary is necessary but, with
ad-hoc signed releases, not sufficient: the firewall sees a new program
and waits for **Allow**. See [[Install and Update#What macOS does after an update]]
and [[Secrets and Signing]].

## Related

- [[Background Services]], [[beagle serve]], [[server-mode]].
- [[agent]], [[rca]]: the tools whose daemons these are.
- [[Install and Update]].
