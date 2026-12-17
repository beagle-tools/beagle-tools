---
title: server-mode
tags: [architecture, server-mode, macos]
created: 2026-12-17
updated: 2026-12-17
---

# server-mode

`beagle server-mode` gets a Mac ready to serve the Beagle [[iOS App]] in
one command, and keeps it awake for a set time while the screen stays
locked. It is the "I'm walking away, keep the agents reachable" switch.
macOS only, CLI only, shipped inside the `beagle` binary. Part of
[[Architecture]]; back to [[Home]].

Code: `server-mode/tui/` (crate `beagle-server-mode`). User guide:
`server-mode/README.md`.

## What `on` does

```text
beagle server-mode on [-t hours]
  1. [[before]] steps from server-mode.toml   (sh -c; must exit 0 unless optional)
  2. start beagle serve's launchd agent ──▶ wait for GET /v1/health
  3. caffeinate -i -s  + a timer that runs `off` at the end
  4. optional startup file (-f), in its own process group
  5. checks ──▶ ✓ / ⚠ / ✗ checklist
  6. lock the screen
  7. one line: "Ready — open Beagle on your phone"  or  "Not ready" (+ a push)
```

### Awake, but always timed

- The power assertion is `caffeinate -i -s`: no idle sleep, no system sleep
  on AC power. The display still sleeps and the screen still locks.
- **Every session ends.** The length comes from `-t`, else the config's
  `hours`, else a built-in default of **4 hours**. More than **24 hours**
  (or zero or less) is refused before anything starts. The limits are
  constants in `server-mode/tui/src/cli.rs`.
- `caffeinate -t` is a backstop in case the timer process dies.
- `beagle server-mode extend <hours>` moves the end later without
  stopping anything: a new `caffeinate` and timer start first, then the old
  ones stop, so the Mac is never without its assertion. The total is still
  capped at the maximum. The phone can do the same through
  `POST /v1/server-mode/extend` on [[beagle serve]].

### beagle serve is started only for the session

server-mode loads serve's launchd agent and then **disables** it for
login. launchd still restarts it if it exits, but after `off` or a reboot
nothing listens until server mode is turned on again. `beagle serve
install` hands it back to "start at every login". See [[Background Services]].

### The checks

| Check | What a problem means |
|---|---|
| serve answers | The phone can't connect |
| macOS firewall allows this `beagle` | An ad-hoc signed build is a new program after each upgrade; until someone clicks Allow, connections are silently dropped (`utils/src/firewall.rs`) |
| TLS certificate days left | `tailscale cert` certificates expire; warns when close |
| push key readable | Not set up (warning), or only an older build's Keychain item (✗: re-sync) |
| agentd running | Started if installed but down |
| exposure | `beagle doctor`'s warnings: password SSH, listeners on every interface, stealth mode, screen sharing, an old pairing token ([[Tailscale and Networking]]) |

The checklist is saved to a state file, so `GET /v1/server-mode` can show
the phone what the Mac last printed without re-running checks.

### Lock

The screen is locked through `osascript` (needs Accessibility access for
the terminal). If a ✗ line needs a click on the Mac, it doesn't lock, so
you can fix it first; `beagle server-mode lock` locks later.

## What `off` does

`off` (run by hand or by the timer) stops `caffeinate`, the startup file
and `beagle serve`, runs the `--on-stop` file and the `[[after]]` steps,
and pushes "stopped" to the phone.

## Lid closed (`--lid`)

`on --lid` uses one `sudo` call to set `pmset disablesleep 1` and leave a
root watchdog behind. The watchdog polls the session's `caffeinate` pid
and restores lid sleep the moment it is gone. So `off`, the timer, a crash
or `caffeinate`'s own backstop all restore it without sudo again. A reboot
kills the watchdog but not the setting, so `on`, `status` and `beagle
doctor` look for a leftover and offer to fix it.

## State and config

- **Config:** `server-mode.toml` in beagle's config directory. Every key
  is optional and flags win: `serve`, `new_pairing`, `lock`, `lid`,
  `hours`, `start_up`, `on_stop`, and `[[before]]` / `[[after]]` steps
  (`name`, `run`, optional `wait`, `timeout`, `optional`).
- **State:** one value per file in a `server-mode/` folder under beagle's
  state directory (pids, start and end times, the checks file, the session
  log). Files are written atomically. `status`, `off` and `log` also
  understand a session started by the old standalone script in its old
  location. See [[State on Disk]].

## How serve reads it

server-mode depends on serve (to start it and build pushes), so serve
can't link server-mode back. The `beagle` binary passes server-mode's
`snapshot` and `extend` functions into serve as hooks (see [[The beagle Binary]]). The snapshot reads the state files only and never changes
anything.

serve also writes the "ending soon" push when a timed session nears its
end ([[Push Notifications]]).

## Related

- [[beagle serve]]: what server mode keeps running.
- [[Background Services]]: serve's launchd agent and agentd.
- [[Security Model]]: why sessions are always timed and checked.
