# server-mode

`beagle server-mode on` gets a Mac ready to serve the Beagle phone app in
one command: it runs your own setup steps (connect a VPN, say), starts
`beagle serve` and waits until it answers, checks what matters, keeps the
Mac awake while the screen stays locked, and ends with one line:
**Ready — open Beagle on your phone** (or what's wrong).

server-mode ships inside the one `beagle` binary; it has no release of its
own. macOS only.

## Use

```sh
beagle server-mode                          # on for 4 hours, then off
beagle server-mode on -t 8                  # for 8 hours (decimals ok, at most 24)
beagle server-mode on --start-up -f run.sh  # also run run.sh in the background
beagle server-mode on --on-stop stop.sh     # run stop.sh when server mode ends
beagle server-mode on --new-pairing         # rotate the pairing token, show the QR code
beagle server-mode on --no-serve            # don't start or stop beagle serve
beagle server-mode on --no-lock             # don't lock the screen now
beagle server-mode on --lid                 # stay awake with the lid closed (sudo; see below)
beagle server-mode extend 2                 # end the session 2 hours later (decimals ok)
beagle server-mode status                   # on/off, time left, the checklist
beagle server-mode log                      # the steps' and startup file's output
beagle server-mode lock                     # lock the screen now
beagle server-mode off                      # sleep again, stop beagle serve, run the after steps
```

`on` prints, for example:

```text
server mode on — awake for 4h
  ✓ step network
  ✓ beagle serve: answering at https://mac.example-tailnet.ts.net:<port>
  ✓ certificate: 80 days left
  ✓ push: configured from the Keychain (key KEY1234567, team ABC123DEFG)
  ✓ agentd: running
  ✓ exposure: nothing found answering beyond this Mac
  screen locked
Ready — open Beagle on your phone
```

## What `on` does, in order

1. **Your `[[before]]` steps** from `server-mode.toml`, each with `sh -c`.
   A step must exit 0; with `wait`, that command is retried until it exits
   0. A failing step stops `on` before anything starts (unless the step
   says `optional = true`, which makes it a warning).
2. **`beagle serve`** (unless `--no-serve` / `serve = false`): installs or
   starts its launchd agent `com.beagle.serve` and waits up to 30 seconds
   for `GET /v1/health` to answer. The agent is then disabled at login
   (`launchctl disable`): launchd still restarts it if it exits, but after
   a reboot it stays down until the next `on`. `--new-pairing` first rotates the
   token and shows the QR code (`beagle serve pair --rotate`).
3. **Awake**: `caffeinate -i -s` (no idle sleep, no system sleep on AC
   power; the display still sleeps), with a timer that runs `beagle
   server-mode off` when it ends (`caffeinate -t` is the backstop). Every
   session ends: after `-t <hours>`, else the config's `hours`, else 4
   hours. More than 24 (or 0 or less) is refused before anything starts.
   `-f <file>` runs the startup file in the background, in its own process
   group.
4. **Checks**: the server answers, the macOS firewall allows this beagle
   version (✗ when it has no entry or blocks it: the phone's connections
   would be dropped; ⚠ for entries of beagle versions that are gone), its
   TLS certificate's days left (a warning under 14), push's key (a warning
   when it is not set up, ✗ when the Keychain holds only an older build's
   push key: run `beagle serve secrets sync`; read without a dialog), agentd running (started if it is
   installed but down), and `beagle doctor`'s exposure warnings.
5. **Lock**: Ctrl-Cmd-Q through `osascript`. That needs Accessibility
   access for your terminal (System Settings → Privacy & Security →
   Accessibility); without it the display sleeps instead, which locks
   after the screen-lock delay. When a ✗ firewall or push line needs a
   click on this Mac and you ran `on` at a terminal, it doesn't lock: fix
   them (firewall: `beagle serve install`, then Allow; push: `beagle serve
   secrets sync`), then `beagle server-mode lock`.
6. **One summary**: "Ready — open Beagle on your phone", or "Not ready"
   with the ✗ lines above it. Not ready also pushes "Server mode · not
   ready" with the first ✗ line to the phone.

`off`, or the timer, stops caffeinate, the timer and the startup file (and
everything it spawned), pushes "Server mode · stopped" to the phone and
gives `beagle serve` 5 seconds to send it, then stops `beagle serve` completely (`launchctl
bootout`, so launchd doesn't restart it, and left disabled at login, so a
reboot doesn't start it either; its token, phones and settings are kept),
then runs the `--on-stop` file and your `[[after]]` steps. If the
end came while the Mac slept (or it restarted), the next `status` finishes
the stop. On battery it still stays awake, and says to plug in. Closing the
lid still sleeps the Mac unless it is on power with an external display, or
you pass `--lid`.

## `extend`: more time

`beagle server-mode extend <hours>` moves the session's end to the later of
its end and now, plus `<hours>`, as long as that is at most 24 hours from
now:

```text
$ beagle server-mode extend 2
server mode extended by 2h — ends in 2h14m (Tue 19:26)
```

A new `caffeinate -t` and timer start first, then the old ones stop, so the
Mac is never without its power assertion; `beagle serve`, the startup file
and `--lid` keep running, and `status` shows the new end. The phone app
does the same through `POST /v1/server-mode/extend` (`docs/serve-api.md`),
and `beagle serve` pushes "Server mode · ends in 15 min" to the phone
first, so there is time to tap it (`docs/serve-push.md`).

It refuses, changing nothing, when server mode is off, when the new end
would be more than 24 hours from now (the message says how much is left to
add), when the session has no end time (one started by a `beagle` from
before every session was timed: run `off`, then `on`), and for a
session it can't extend safely: one started by the old standalone script,
or a `--lid` session started by a `beagle` from before `extend` existed
(its watchdog follows the first `caffeinate`; run `off`, then `on` again).

## `--lid`: awake with the lid closed

`--lid` (or `lid = true` in the config; `--no-lid` overrides it) runs
`sudo pmset -a disablesleep 1` once `caffeinate` is up; sudo asks for your
password in the terminal, and nothing is stored. Left on, that setting
stops the Mac from *ever* sleeping (a closed laptop in a bag drains and
gets hot), so it is always undone:

- The same sudo call leaves a root watchdog that checks the `caffeinate`
  named in the session's `caffeinate.pid` every 5 seconds (re-reading the
  file, so `extend` can swap in a new one) and runs `pmset -a disablesleep
  0` as soon as it is gone, or the file is: after `off`, the timer,
  `caffeinate -t`'s backstop or a crash, with no second password.
- `off` checks that lid sleep came back, and restores it itself if not
  (`sudo -n`, then sudo with a prompt in a terminal). If it can't, it says
  so with the command to run.
- A reboot ends the watchdog but keeps the setting. The next `on` and
  `status` see a leftover `SleepDisabled 1` while server mode is off, warn,
  and offer to restore it; `beagle doctor` warns too.

If sudo is refused (not an admin, a managed Mac whose policy blocks
`pmset`, no terminal), `on` warns and carries on without `--lid`: the Mac
stays awake with the lid open, and sleeps when you close it. On battery,
`--lid` adds a warning to plug in. Check it with `pmset -g | grep
SleepDisabled`.

## Config: `~/.config/beagle/server-mode.toml`

Every key is optional; with no file, `on` is serve + awake + lock. Flags
override the file.

```toml
serve = true            # start beagle serve on `on`, stop it on `off`
new_pairing = false     # rotate the pairing token on every `on`
lock = true             # lock the screen once on
lid = false             # stay awake with the lid closed (--lid, needs sudo)
hours = 8               # default -t (built in: 4; at most 24)
start_up = "~/bin/run.sh"   # default -f (runs for the whole session)
on_stop = "~/bin/stop.sh"   # default --on-stop

# Run in order by `on`, before beagle serve starts. Each must exit 0.
[[before]]
name = "network"
run = "tailscale up"          # any command; this one connects Tailscale
wait = "tailscale ip -4"      # optional: retried until it exits 0
timeout = 60                  # seconds for `run`, and again for `wait`
optional = false              # true: a failure only warns

# Run by `off` / the timer, after beagle serve stops.
[[after]]
name = "note"
run = "echo server mode ended at $(date)"
```

The Tailscale lines are only an example: server-mode itself knows nothing
about any VPN. If `tailscale up` needs a login, the step fails with its
message; log in (menu-bar icon → Log in), then run `on` again. Leave
Tailscale connected after `off` simply by not adding an `[[after]]` step
for it.

Output of every step goes to the session log, `beagle server-mode log`.

## State

One value per file in `$XDG_STATE_HOME/beagle/server-mode/` (default
`~/.local/state/beagle/server-mode/`): `caffeinate.pid`, `timer.pid`,
`startup.pid`, `since`, `until`, `file`, `serve` (on started beagle serve),
`on_stop`, `lid` (`follows`: the watchdog follows `caffeinate.pid`; `1`
from an older `beagle`), `checks` (the checklist `on` or `status` last
printed), and `startup.log` (the session log). Each is written atomically.
`off` removes all but the log; `extend` rewrites `caffeinate.pid`,
`timer.pid` and `until`.

The Beagle iPhone app shows server mode on its home screen ("Server mode:
on · 2h left") through `beagle serve`'s read-only `GET /v1/server-mode`
(`docs/serve-api.md`), which reads these files and changes nothing; its
`POST /v1/server-mode/extend` runs `extend`.

A session started by the older standalone `server-mode` script (state in
`~/.local/state/server-mode/`) is still seen by `status` and `log`, stopped
by `off`, and blocks `on` until it is off.
