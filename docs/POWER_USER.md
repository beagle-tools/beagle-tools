# The Beagle power-user guide

One page for running every Beagle tool day to day: the commands, the keys,
where your data lives, serving it to your phone, push notifications, the Rex
hook, and what to do when something breaks. It links to each tool's own docs
for depth instead of repeating them.

**Contents:**
[1. Who this is for](#1-who-this-is-for) ·
[2. The kit on one page](#2-the-kit-on-one-page) ·
[3. Every command, briefly](#3-every-command-briefly) ·
[4. One keymap for every TUI](#4-one-keymap-for-every-tui) ·
[5. Where everything lives](#5-where-everything-lives) ·
[6. Keeping current](#6-keeping-current) ·
[7. Your Mac as a server](#7-your-mac-as-a-server-beagle-serve-over-tailscale) ·
[8. Server mode](#8-server-mode) ·
[9. The iPhone app from source](#9-the-iphone-app-from-source) ·
[10. Pairing and notification settings](#10-pairing-and-notification-settings) ·
[11. Push notifications end to end](#11-push-notifications-end-to-end) ·
[12. `beagle events emit`](#12-beagle-events-emit) ·
[13. Rex](#13-rex) ·
[14. Recipes](#14-recipes) ·
[15. Troubleshooting](#15-troubleshooting)

## 1. Who this is for

You have installed `beagle` and run `beagle setup`
([`GETTING_STARTED.md`](GETTING_STARTED.md), Path A), and now you want to
use the whole kit: watch agents from the terminal and the phone, get a push
when one needs you, and leave the Mac serving while you're away.

Examples use neutral placeholders. Swap in your own:

| Placeholder | Means |
|---|---|
| `my-mac.example-tailnet.ts.net` | your Mac's Tailscale MagicDNS name |
| `ABC123DEFG` | your Apple Team ID |
| `KEY1234567` | your APNs Key ID |
| `com.example.beagle` | your own reverse-DNS bundle ID, if you need one |
| `acme/widgets#42` | a GitHub PR |

## 2. The kit on one page

```text
  you ──▶ Claude Code / Codex (with the /scout, /beagle skills)
              │ plans, writes, reports
              ▼
  ┌─────────────────────────────── your Mac ───────────────────────────────┐
  │ beagle scout · rca · recap · standup · tandem · agent   (TUIs + CLIs)  │
  │        │ plain files / SQLite                    │ status changes      │
  │        ▼                                         ▼                     │
  │   each tool's store                ~/.local/state/beagle/events/*.jsonl│
  │        │ read-only                               │ followed every 2 s  │
  │        └──────────────▶ beagle serve ◀───────────┘                     │
  └────────────────────────────┬──────────────────────┬────────────────────┘
               HTTPS + token, over Tailscale      push, through Apple (APNs)
                               ▼                      ▼
                         Beagle for iPhone ◀──────────┘
```

| Tool | What it's for | Docs |
|---|---|---|
| `beagle scout` | Agents plan a goal as ordered tasks; you watch them live | [`scout/`](../scout/README.md) |
| `beagle rca` | Root-cause write-ups; a daemon turns a reviewed RCA into a fix PR | [`rca/`](../rca/README.md) |
| `beagle recap` | A PR's diff next to a plain-language write-up | [`recap/`](../recap/README.md) |
| `beagle standup` | Your standup: one overview, then a write-up per ticket | [`standup/`](../standup/README.md) |
| `beagle tandem` | Review PRs with an agent; comments stay local until you post | [`tandem/`](../tandem/README.md) |
| `beagle agent` | agentd: scheduled agent jobs, each in its own tmux session | [`agent/`](../agent/README.md) |
| `beagle crew` | One manager chat; a lead (Claude Code session) per open scout project, with workers, under one set of rules | [`crew/`](../crew/README.md) |
| `beagle serve` | Every tool's data, read-only over HTTPS, plus pushes | [`beagle/serve/`](../beagle/serve/README.md) |
| `beagle server-mode` | Get the Mac ready to serve: awake, locked, checked | [`server-mode/`](../server-mode/README.md) |
| Beagle for iPhone | Scout, Agent, Rex and server mode in your pocket | [`ios/`](../ios/README.md) |

## 3. Every command, briefly

`beagle <tool> --help` is always the authoritative list. This table is the
map.

| Command | What it does |
|---|---|
| `beagle help [tool]`, `beagle version [list]` | The tool list or one tool's help; the version, or a picker of releases to install |
| `beagle update [--check] [--version X.Y.Z]` | Update every tool at once (`brew upgrade` under Homebrew) |
| `beagle setup [--yes] [--skip <id>] [--only <ids>]` | One-time steps: `rca-skills`, `scout-skills`, `crew-skills`, `scout-hooks`, `scout-store` |
| `beagle doctor` | Read-only checks: old binaries on `PATH`, `gh`, `tmux`, skills, hooks, serve, push, a leftover lid setting |
| `beagle events emit …` | Write a push event to the spool (today only `--tool rex`; [§12](#12-beagle-events-emit)) |
| `beagle agent` | agentd: `top` (the default), `apply`, `get`, `run`, `logs`, `resume`, `kill`, `attach`, `status`, `errors`, `daemon`, `examples list`/`examples install <name>` (ready-made projects: demo, baseline, recap); `-j <job> -p k=v` runs a job |
| `beagle crew` | Status with no arguments (`--json` too), plus `manager`, `start`/`lead`/`stop`, `stop --all`/`unstop`, `audit`, `watch` (`install`/`uninstall`/`status`), `sweep`, `config check`; leads run `ready`, `brain write`, `worker run`/`resume` ([§14](#run-one-chat-over-every-project-crew)) |
| `beagle rca` | The TUI, plus `new`, `list`, `status`, `log`, `pr`, `ticket`, `handoff`, `archive`, `export`, `skill`, `agent`, `agentd` and more |
| `beagle recap` | The TUI, plus `new`, `refresh`, `list`, `sync`, `show`, `comments`, `path`, `archive`, `merge-check`, `guide` |
| `beagle scout` | The TUI, plus `list`, `show`, `root`, `init`, `new`, `task …`, `log`, `watch`, `hook`, `notify`, `skill` |
| `beagle standup` | The TUI, plus `new`, `ticket`, `done`, `list`, `show`, `last`, `path`, `guide` |
| `beagle tandem` | The review TUI, plus `paths`, `prs`, `comments`, `add`, `list` and the reviewer's `claim`/`ingest`/`fail` |
| `beagle serve` | The server, plus `pair`, `install`, `uninstall`, `status`, `push setup/test`, `secrets sync/status/clear` |
| `beagle sandbox` | In progress: `plan new <name>`, `plan check <file>` (the plan format for unattended sandbox runs), `image build` (the agent image, via podman) |
| `beagle server-mode` | `on [-t <hours>] [-f <file>] [--on-stop <file>] [--lid] …`, `extend <hours>`, `status`, `log`, `lock`, `off` |

`beagle standup done` arrives in the next `beagle` release (after 0.18.0).

**The agent skills.** `beagle setup` installs these for Claude Code (and
Codex prompts):

| Type | What it does |
|---|---|
| `/scout <goal>` | Plans the goal as a scout project of small tasks, then keeps each task's status true as it works |
| `/scout-build <project>` | Works an existing scout project task by task |
| `/beagle` | Investigates an incident and writes the RCA workspace live |
| `/beagle-review <id>` | Loads an RCA to answer questions about it |
| `/beagle-review-pr <PR>` | Starts the `pr-review` agent job on one PR and says where to follow it |

## 4. One keymap for every TUI

rca, scout, recap, standup, Tandem's review TUI and agenttop
(`beagle agent`) share one keymap, so a key never refreshes in one tool and
writes to GitHub in another. The full rules are in
[`CODING_STANDARDS.md`](CODING_STANDARDS.md#terminal-uis).

| Job | Keys |
|---|---|
| Move | `j`/`k` or `↑`/`↓`; `g`/`G` top and bottom; `ctrl-d`/`ctrl-u` page |
| Open / back | `Enter`; `Esc` or `b` |
| Tabs | `Tab`, `]` and `[` cycle; `1`–`9` jump |
| Help / quit | `?`; `q` or `Q` |
| Reload, search | `r`; `/` |
| Browser, editor | `o`; `E` |
| Copy | `y` the line or selection, `Y` the URL, `i` the id |
| Resize the side pane | `w`, then `←`/`→` or `h`/`l`, `0` for the default, `Esc` to leave (not saved) |

**GitHub writes are capitals and always ask `y`/`n` first:** `A` approve,
`M` merge, `P` post or publish, `D` ready ↔ draft, `X` close.

The extras worth learning per tool:

| TUI | Keys | Full list |
|---|---|---|
| scout | `F` follow the working task, `space` page; tabs Task · Outcome · Session · Project · Log | [`scout/tui/README.md`](../scout/tui/README.md#keys) |
| recap | `n`/`N` next file or thread, `v` select, `t` ticket, `a` archive, `s` show the archive | [`recap/tui/README.md`](../recap/tui/README.md#keys) |
| standup | `d` pick a day, `[`/`]` older or newer, `p` PRs, `v` select | [`standup/tui/README.md`](../standup/tui/README.md#keys) |
| rca | `f` filter, `F` follow, `\` find everywhere, `t` status, `m` agents, `S` settings, `x` export | [`rca/docs/reference.md`](../rca/docs/reference.md#tui-keys) |
| tandem | `P` post, `A` approve, `x` dismiss, `e` re-review, `z` full-width diff | [`tandem/docs/CLI.md`](../tandem/docs/CLI.md#the-review-tui) |
| agenttop | `R` run or resume (confirms), `x` kill, `t` open the tmux session, `w` the write-up, `f` running only | [`agent/README.md`](../agent/README.md#watching-and-steering) |

**Watch an agent's commands live.** With the scout hooks installed
(`beagle setup` step `scout-hooks`), open a second pane beside Claude Code:

```sh
beagle scout watch           # pick a recorded session (fzf), then stream its commands
beagle scout watch --list    # recorded sessions, newest first
```

More in [`scout/tui/README.md`](../scout/tui/README.md#watch-an-agents-commands).

## 5. Where everything lives

All of it is plain files on your Mac. `$XDG_CONFIG_HOME` and
`$XDG_STATE_HOME` move the `~/.config` and `~/.local/state` paths.

| Path | What | Written by | Safe to delete? |
|---|---|---|---|
| `~/.config/beagle/<tool>.toml` (`scout`, `rca`, `recap`, `standup`, `tandem`, `agents`, `server-mode`) | each tool's config | you | yes: the tool runs on defaults |
| `~/.scout` (or the folder holding `.scout-store`) | scout projects and tasks, plus `.sessions/` recordings | `/scout`, `beagle scout …` | no: it is your data |
| `<root>/rcas/`, `<root>/recaps/`, `<root>/standups/` | RCAs, recaps, standup reports | the agents and the CLIs | no: it is your data |
| `~/.config/beagle/serve.toml` (mode `0600`) | serve's token, host, port, `[push]`, `[secrets] command` | `serve pair`, `push setup`, `secrets sync` | yes, but every phone must pair again |
| `~/.config/beagle/serve/<host>.crt`, `.key` | the HTTPS certificate | `tailscale cert` | yes: make a new one |
| `~/.config/beagle/serve/AuthKey_<id>.p8` | the APNs key, if you used `push setup` | `serve push setup` | only if the key is in a secret manager too |
| `~/.local/state/beagle/serve/` | `serve.{out,err}.log`, `devices.json` (phones), `push-cursor.json`, `server-mode-alert.json` | `beagle serve` | logs yes; `devices.json` unregisters every phone |
| `~/.local/state/beagle/events/<tool>.jsonl` (+ `.1`) | the push spool, rotated at 1 MiB | the tools, `beagle events emit` | yes |
| `~/.local/state/beagle/server-mode/` | the running session's pids, end time and `startup.log` | `server-mode on/extend/off` | only while server mode is off |
| `~/.config/agentd/`, `~/.local/state/agentd/` | agentd's manifests and its `state.db`, logs, worktrees | you; agentd | manifests no; state loses run history |
| `~/.local/state/beagle-agent/` | the rca agent daemon's jobs, logs and worktrees | `beagle rca agentd` | loses its run history |
| `~/Library/Application Support/tandem/`, `…/tandem-tui/` | Tandem's caches, runs and settings | Tandem | caches yes |
| `~/Library/LaunchAgents/com.beagle.serve.plist`, `com.beagle.agentd.plist`, `com.agentd.daemon.plist` | the background services | each tool's `install` | use the tool's `uninstall` instead |
| `~/.config/beagle/crew.toml`, `~/.local/state/beagle/crew/` | crew's config (models, folders, brains, limits); its state: lead records, `audit.jsonl`, `STOP`, watcher logs, brain outbox | you; crew | config no; state yes once `beagle crew stop --all` has run, but you lose the audit log and leads start fresh |
| `~/.claude/settings.json` | Claude Code hooks (scout's, and the Rex hook in [§13](#13-rex)) | `scout hook install`, you | no: remove a hook with its `uninstall` |
| `~/.claude/skills/<name>/` | the agent skills | `beagle setup` | yes: `beagle setup` puts them back |
| macOS Keychain, service `dev.beagletools.serve` | the APNs key, Key ID and Team ID | `serve secrets sync` | yes: `beagle serve secrets clear` |
| iPhone Keychain (this device only) | the pairing token | the app | Unpair in the app |

Per-tool detail: [scout](../scout/tui/README.md#on-disk),
[rca](../rca/docs/reference.md#finding-the-store),
[recap](../recap/tui/README.md#where-recaps-live),
[standup](../standup/tui/README.md#where-reports-live),
[agentd](../agent/docs/configuration.md#where-things-live),
[serve](../beagle/serve/README.md#files),
[server-mode](../server-mode/README.md#state).

**Ask a tool where its store is:**

```sh
beagle scout root      # the store in use, and why
beagle recap path      # the recaps/ folder
beagle standup path    # the standups/ folder
beagle tandem paths    # Tandem's database, runs, settings and the review TUI's store
```

**Move a store.** Every tool looks in the same order: `--root <dir>`, then
`$BEAGLE_<TOOL>_ROOT` (`BEAGLE_SCOUT_ROOT`, `BEAGLE_RCA_ROOT`,
`BEAGLE_RECAP_ROOT`, `BEAGLE_STANDUP_ROOT`), then a marker file found walking
up from where you are (`.scout-store`, `.beagle`), then `root` in the tool's
config, then the default. To move scout's for good:

```sh
mv ~/.scout ~/notes/scout
```

```toml
# ~/.config/beagle/scout.toml
root = "~/notes/scout"
```

Then `beagle scout root` should name the new folder.

`beagle serve` copies the store variables when you run
`beagle serve install`, so run it again after moving a store.

**Back it up.** The scout, rca, recap and standup stores are plain Markdown
and TOML, so git is the backup:

```sh
cd "$(beagle scout root | cut -f1)"
git init && git add -A && git commit -m "scout store"
```

Never put `serve.toml`, the `.p8` key or anything under `~/.local/state` in
a repo.

**What leaves the Mac.** The stores never do. `beagle serve` answers only
over your tailnet, and only with a token. A push carries its title, subtitle
and a short body through Apple to your phone. The tools that work on GitHub
(recap, tandem, rca's fix PRs) talk to it through `gh`, and your agents talk
to their model provider.

## 6. Keeping current

```sh
beagle update --check     # installed vs the latest release
beagle update             # every terminal tool at once
beagle doctor             # anything missing, or old binaries shadowing this one
```

After every upgrade, also run:

```sh
beagle serve secrets sync   # only if the push key is in the Keychain (it also restarts serve)
beagle serve install        # otherwise: restart serve on the new binary
```

If server mode manages serve ([§8](#8-server-mode)), skip `install` (it would
make serve start at every login again): run `beagle server-mode off`, then
`beagle server-mode on`.

Why the sync: `beagle` is ad-hoc signed, so each build is a new app to the
Keychain, and a Keychain item answers only the build that created it. The
sync deletes the three items and creates them again from the new binary.
Until you run it, `beagle serve status` says "Keychain access needs
approval" and push stays off. Details in
[`serve-push.md`](serve-push.md#keeping-the-key-in-a-secret-manager).

The desktop apps (Tandem, Beagle RCA, Agentdesk) update themselves from
inside the app.

## 7. Your Mac as a server: `beagle serve` over Tailscale

`beagle serve` hands every tool's data to the phone: read-only JSON over
real HTTPS, bound to the Mac's Tailscale address, behind a bearer token.

**Before you start:** Tailscale on the Mac and the phone, signed in to the
same tailnet, with **MagicDNS** on and **HTTPS Certificates** enabled
(Tailscale admin console → DNS → HTTPS Certificates).

```text
 beagle serve pair ──▶ tailscale cert ──▶ beagle serve install ──▶ scan the QR code
 (token + host into    (cert + key into    (launchd: starts at     (the app checks the
  serve.toml)           ~/.config/beagle/   login, restarts if      server answers, then
                        serve/)             it exits)               saves the token)
```

```sh
beagle serve pair            # makes the token; prints the exact tailscale cert command
mkdir -p ~/.config/beagle/serve
tailscale cert \
  --cert-file ~/.config/beagle/serve/my-mac.example-tailnet.ts.net.crt \
  --key-file  ~/.config/beagle/serve/my-mac.example-tailnet.ts.net.key \
  my-mac.example-tailnet.ts.net
beagle serve install         # run it in the background
beagle serve status          # running? url, token set, phones registered, push
beagle serve pair            # same token again: now scan the QR code with the app
```

**Renew the certificate.** `tailscale cert` certificates last 90 days. Run
the same `tailscale cert` command again, then `beagle serve install` to
restart. `beagle server-mode on` warns when fewer than 14 days are left.

**Rotate the token** when a phone is lost or the token leaked. Every phone
is logged out and must pair again:

```sh
beagle serve pair --rotate
```

**Check it from the Mac** (the token is in `~/.config/beagle/serve.toml`):

```sh
curl https://my-mac.example-tailnet.ts.net:8787/v1/health
```

Everything else, including the config keys and the troubleshooting table,
is in [`beagle/serve/README.md`](../beagle/serve/README.md). The API is
[`serve-api.md`](serve-api.md).

## 8. Server mode

`beagle server-mode on` gets the Mac ready to serve in one command: your
own setup steps, `beagle serve` started and checked, the Mac kept awake, the
screen locked, and one line at the end: **Ready — open Beagle on your
phone** (or what's wrong).

```sh
beagle server-mode on -t 8           # serve for 8 hours, then sleep again
beagle server-mode extend 2          # move the end 2 hours later
beagle server-mode status            # on or off, time left, the checklist
beagle server-mode log               # output of your steps and startup file
beagle server-mode off               # stop now: serve stops, the Mac can sleep
```

`extend` shipped in `beagle` 0.18.0; run `beagle update` if yours says
"unknown command". Every session ends: without `-t` it lasts 4 hours, and
neither `-t` nor `extend` can put the end more than 24 hours from now.

Useful flags for `on`:

| Flag | Does |
|---|---|
| `-t <hours>` | How long until it ends (decimals are fine; default 4, at most 24). 15 minutes before the end, the phone gets a push |
| `-f <file>` | Run a startup file in the background for the whole session |
| `--on-stop <file>` | Run a file when server mode ends |
| `--lid` | Stay awake with the lid closed. Runs `sudo pmset -a disablesleep 1`; a root watchdog sets it back as soon as server mode stops |
| `--new-pairing` | Rotate the token and show a fresh QR code |
| `--no-serve`, `--no-lock` | Leave `beagle serve` alone; don't lock the screen |

**Server mode owns `beagle serve` while you use it.** `on` starts serve and
disables it at login, and `off` (or a reboot) leaves it stopped. To go back
to serve starting at every login, run `beagle serve install`.

**Your own steps** go in `~/.config/beagle/server-mode.toml`. For example,
connect Tailscale before serve starts:

```toml
hours = 8

[[before]]
name = "network"
run = "tailscale up"
wait = "tailscale ip -4"
timeout = 60
```

On the phone, the home screen shows server mode and the time left. Tap the
timer to extend the session from the phone; it does what
`beagle server-mode extend` does on the Mac (needs `beagle` 0.20.0). Pushes
for server mode are in [§11](#11-push-notifications-end-to-end). Every flag
and key is in [`server-mode/README.md`](../server-mode/README.md).

## 9. The iPhone app from source

There is no App Store or TestFlight build. You build it in Xcode and install
it on your own phone. The full steps are in
[`ios/README.md`](../ios/README.md); these are the parts people trip on.

**You need a paid Apple Developer Program team.** The app's committed
entitlements (`ios/Beagle.entitlements`) turn on Push Notifications
(`aps-environment`) and Communication Notifications
(`com.apple.developer.usernotifications.communication`). As far as we know,
a free personal team can't sign either capability, so it can't build the
app as committed.

**Two targets need signing.** The app is **Beagle**, and it embeds the
**BeagleNotificationService** extension, which draws each push with its
tool's name and icon. In Xcode, open `ios/Beagle.xcodeproj`, then for *both*
targets: Signing & Capabilities → pick your **Team**.

**If `dev.beagletools.beagle` is taken for your team**, change the bundle
ID on both targets, keeping the extension's as the app's plus a suffix:

| Target | Bundle ID |
|---|---|
| Beagle | `com.example.beagle` |
| BeagleNotificationService | `com.example.beagle.NotificationService` |

Never commit your Team, a provisioning profile or a bundle-ID override.
`make standards` fails the signing ones.

**Install from the command line** (after picking the Team in Xcode once):

```sh
xcodebuild -project ios/Beagle.xcodeproj -scheme Beagle \
  -destination 'generic/platform=iOS' -configuration Debug \
  -derivedDataPath build/ios -allowProvisioningUpdates build
xcrun devicectl list devices
xcrun devicectl device install app --device <device id> \
  build/ios/Build/Products/Debug-iphoneos/Beagle.app
```

The first time, turn on Developer Mode if iOS asks, and trust the developer
profile on the phone (Settings → General → VPN & Device Management).

**Just looking?** Run it in the Simulator with the launch argument
`-demo-server`. It pairs with a fake server inside the app, so no Mac setup
is needed.

**What's on the home screen:** Scout (projects, tasks, the log), Agent
(agentd's jobs as workflows, runs, write-ups and logs), Rex (sessions that
are done or need you), Tandem (the review queue and each PR's verdict,
summary and local comments, read-only), Sandbox (each `beagle sandbox`
run's status, checkpoint, PR stack and recent proxy traffic, read-only),
Recap (each recap's write-up and diagrams, diff and comment threads with
their agent reviews, read-only), Standup (the latest report's overview,
tickets and diagrams, older reports a tap away, read-only), RCA (each
root-cause analysis's sections, diagrams, tickets and PRs, read-only) and the
server-mode card.

## 10. Pairing and notification settings

1. On the Mac: `beagle serve pair`. It shows a QR code.
2. In the app: the gear on the home screen → **Pair with your Mac** → **Scan
   the QR code**. The iPhone Camera app works too, and so does pasting the
   `beagle://pair?…` link.
3. The gear → **Notifications** → **Turn on notifications**. Allow them when
   iOS asks.
4. Pick what you want per tool. Each tool has its own section, with a
   switch per kind of event ([§11](#11-push-notifications-end-to-end) lists
   them).
5. Tap **Send a test notification**, or run `beagle serve push test` on the
   Mac.

The token lives in the iPhone Keychain, on this device only. **Unpair**
tells the Mac to stop pushing to the phone, then forgets the token.
Banners, sounds and Focus are iOS's own settings: Settings → Notifications
→ Beagle.

## 11. Push notifications end to end

The Mac sends pushes itself, through Apple's push service (APNs), with your
own key. There's no relay and no third party.

```text
 a tool changes state            beagle serve (Mac)                 Apple         iPhone
 ────────────────────            ──────────────────                 ─────         ──────
 append one JSON line ──▶ events/<tool>.jsonl
                          follower reads it every 2 s
                          for each phone: is this kind on?
                          sender ──HTTP/2 + JWT (your .p8)──▶ APNs ──▶ banner; tap opens
                                                                       the right screen
```

**One-time setup.**

1. In your Apple developer account: Certificates, IDs & Profiles → Keys →
   **+** → tick **Apple Push Notifications service (APNs)** → download
   `AuthKey_<KEYID>.p8`. Apple lets you download it once. Note the Key ID
   and your Team ID.
2. Give it to the Mac, either as a file:

   ```sh
   beagle serve push setup --key ~/Downloads/AuthKey_KEY1234567.p8 \
     --key-id KEY1234567 --team-id ABC123DEFG
   ```

   or from a secret manager that holds `BEAGLE_APNS_KEY`,
   `BEAGLE_APNS_KEY_ID` and `BEAGLE_APNS_TEAM_ID` (the values go into the
   macOS Keychain, never a file):

   ```sh
   beagle serve secrets sync --from "<command that prints the three as JSON or KEY=VALUE>"
   beagle serve secrets status
   ```

3. Pair the phone and turn notifications on ([§10](#10-pairing-and-notification-settings)).
4. `beagle serve push test` sends "Beagle · test push" to every registered
   phone and prints Apple's answer.

**What pushes, by tool.** Each kind can be switched on or off per phone.

| Tool | Kind | Default | Since |
|---|---|---|---|
| scout | `blocked` (a task needs you, with sound), `project_started`, `project_done`, `task_paused` | on | 0.18.0 |
| scout | `task_done`, `task_started` | off | 0.18.0 |
| rex | `blocked` (with sound), `done`; `notification` (noisy) | on, on; off | 0.18.0 |
| agent | `run_failed`: a run failed or timed out | on | 0.18.0 |
| rca | `fix_pr_opened`, `gave_up` (with sound) | on | 0.18.0 |
| server-mode | `ending_soon`: 15 minutes left (with sound); tapping it opens the extend sheet from 0.20.0 | on | 0.18.0 |
| server-mode | `stopped`, `not_ready` | on | 0.19.0 |
| tandem | `review_ready`, `review_failed` | on | 0.19.0 |
| tandem | `review_lgtm`: an LGTM review, filed straight to done | on | 0.33.0 |
| standup | `ready` (from `beagle standup done`) | on | 0.19.0 |
| recap | `pr_closed`, `new_comments`, `ready` | on | 0.20.0 |

"Since" is the first `beagle` release with that push. The phone's settings screen lists
whatever the Mac's `beagle serve` offers.

**Limits.** Pushes go out only while the Mac is awake and `beagle serve`
runs. An event more than 10 minutes old when serve reads it is dropped, so
a Mac that slept doesn't wake the phone with old news. `BEAGLE_EVENTS=0`
stops a tool writing its events. `SCOUT_NOTIFY=0` only silences scout's
macOS banners.

The full design, with every field and kind, is
[`serve-push.md`](serve-push.md).

## 12. `beagle events emit`

Writes one event to the spool, for a tool that lives outside this repo.
Today that's Rex ([§13](#13-rex)).

```sh
printf 'Allow edit to src/lib.rs?' | beagle events emit --tool rex \
  --kind blocked --project session:01a251ad --project-title api \
  --task-title tests --body -
```

| Flag | Meaning |
|---|---|
| `--tool rex` | the tool (required) |
| `--kind` | `blocked`, `done` or `notification` push; `working` records state only and never pushes (required) |
| `--project` | the Rex session id, `session:…` (required) |
| `--project-title`, `--task-title` | the session name, and the tab or window name |
| `--body <text>` or `--body -` | the text; `-` reads stdin. Escape codes are stripped |
| `--title`, `--subtitle`, `--link` | override the defaults (`Rex · <session>`, `■ Needs you: <tab>`, `beagle://rex/sessions/<id>`) |
| `--rex-block-id`, `--rex-host` | the output block, and which machine sent it |

It exits 2 on a usage error (an unknown tool or kind included), and 1 if
the spool can't be written. `BEAGLE_EVENTS=0` checks the arguments and
writes nothing, which is handy for testing a hook:

```sh
BEAGLE_EVENTS=0 beagle events emit --tool rex --kind done --project session:test && echo ok
```

## 13. Rex

Rex is a terminal multiplexer with its own iPhone app. Until Rex ships its
own push notifications, a Claude Code hook in a Rex pane runs
`beagle events emit`, and `beagle serve` pushes it to the Beagle app. It's
a stopgap: small, and easy to remove when Rex can push for itself.

```text
 Claude Code in a Rex pane ──hook──▶ beagle-rex-hook.sh ──▶ beagle events emit
                                                               │
 Beagle app ◀── push ── APNs ◀── beagle serve ◀── events/rex.jsonl
     │ tap a session
     ▼
 "Open Rex" shortcut ──▶ the Rex app
```

**The hook script.** Save it as `~/bin/beagle-rex-hook.sh` and make it
executable (`chmod +x ~/bin/beagle-rex-hook.sh`). It needs `jq`, and does
nothing outside a Rex pane, so it's safe to leave on everywhere.

```sh
#!/bin/sh
# Claude Code hook: tell the Beagle app an agent in a Rex pane finished
# (done), needs you (blocked) or went back to work (working).
#   beagle-rex-hook.sh done | blocked | working
# Never fails or slows the hook.

kind=$1
input=$(cat)

[ -n "$REX_BLOCK" ] || exit 0                       # not in a Rex pane
command -v rex >/dev/null 2>&1 || exit 0
command -v jq >/dev/null 2>&1 || exit 0
beagle=$(command -v beagle) || exit 0

whoami=$(rex whoami --json 2>/dev/null) || exit 0
session=$(printf '%s' "$whoami" | jq -r '.session_id // empty')
window=$(printf '%s' "$whoami" | jq -r '.window_id // empty')
[ -n "$session" ] || exit 0

windows=$(rex window ls --json -s "$session" 2>/dev/null)
session_name=$(printf '%s' "$windows" | jq -r '.label // empty')
tab=$(printf '%s' "$windows" | jq -r --arg w "$window" \
  '.windows[]? | select(.window_id == $w) | .label // empty')
case $tab in "Window "*) tab= ;; esac               # unnamed windows say nothing

# The body: the agent's last message (Stop) or why it needs you (Notification).
body=$(printf '%s' "$input" | jq -r '.last_assistant_message // .message // empty')

printf '%s' "$body" | "$beagle" events emit --tool rex --kind "$kind" \
  --project "$session" --project-title "${session_name:-Rex}" \
  --task-title "$tab" --body - \
  --rex-block-id "$REX_BLOCK" --rex-host "$(hostname -s)" >/dev/null 2>&1

exit 0
```

**Wire it into Claude Code.** Add these to the `hooks` object in
`~/.claude/settings.json`. Keep any hooks already there, such as scout's.

```json
{
  "hooks": {
    "Stop": [
      { "hooks": [{ "type": "command", "command": "$HOME/bin/beagle-rex-hook.sh done" }] }
    ],
    "Notification": [
      {
        "matcher": "permission_prompt|elicitation_dialog",
        "hooks": [{ "type": "command", "command": "$HOME/bin/beagle-rex-hook.sh blocked" }]
      }
    ],
    "UserPromptSubmit": [
      { "hooks": [{ "type": "command", "command": "$HOME/bin/beagle-rex-hook.sh working" }] }
    ]
  }
}
```

- **Stop → `done`**: the agent finished its turn. A quiet push.
- **Notification → `blocked`**: only for a permission prompt or a question,
  so idle reminders don't buzz the phone. A push with sound.
- **UserPromptSubmit → `working`**: you answered, so the session drops off
  the app's Rex screen. It never pushes.

**The Rex screen.** It lists each session that is done or needs you, newest
first. A session's newer push replaces its older one in Notification Center.

**Tapping a session opens Rex** through a shortcut, because iOS won't let
Beagle open `rex://` itself. Make it once on the phone:

1. Shortcuts → **+** → **Search Actions** → **Open App**.
2. Tap **App** and pick **Rex**.
3. Name the shortcut exactly **Open Rex**, then **Done**.

Rex opens on the session it was last on (Rex has no link to a session).
Without the shortcut, the tap says "Couldn't open Shortcuts". Rex's own app,
which connects to the Mac's Rex sessions, is Rex's feature: see Rex's
documentation.

## 14. Recipes

### Leave the Mac serving overnight

```sh
beagle server-mode on -t 10 --lid    # 10 hours, awake even with the lid closed (asks for sudo)
beagle server-mode status            # the checklist: serve, certificate, push, agentd
```

Close the lid and go. Before the end you get "Server mode · ends in 15 min"
on the phone; tap it to extend from the phone, or run
`beagle server-mode extend 4` on the Mac.
When it ends, the Mac stops serving, lid sleep comes back, and it can sleep
again. If it rebooted in the night, `beagle server-mode status` or
`beagle doctor` offers to restore lid sleep.

### Watch agents from your phone

```text
 /scout in Claude Code ──▶ scout store ──▶ beagle serve ──▶ Scout screen
        │ task blocked                         │
        └──▶ events/scout.jsonl ───────────────┴──▶ push: "■ Needs you"
```

1. Serve the Mac ([§7](#7-your-mac-as-a-server-beagle-serve-over-tailscale)
   or [§8](#8-server-mode)) and turn on notifications
   ([§10](#10-pairing-and-notification-settings)).
2. In Claude Code, start the work with `/scout <goal>`. The agent plans
   tasks and keeps their status true.
3. When a task is blocked, the phone buzzes. Tap it to open that task.
4. In Rex, the hook ([§13](#13-rex)) also pushes when any agent finishes or
   asks permission, even without scout.
5. Scheduled jobs: a failed or timed-out agentd run pushes too. Open the
   Agent screen for its write-up and log, then on the Mac:

   ```sh
   beagle agent errors              # what broke in the last 48 hours
   beagle agent resume <run id>     # run the failed step again, in its chain
   ```

### Get a recap of every PR you open

```text
 beagle agent -j recap ──▶ gate (gh, store, any PRs?) ──▶ claude writes recaps
                                                              │ beagle recap done
 beagle recap  ◀── <store>/<repo>-<n>/summary.md ──▶ beagle serve ──▶ Recap screen + push
```

```sh
beagle agent examples install recap   # the ready-made job, into ~/.config/agentd/manifests/recap/
beagle agent apply
beagle agent -j recap                 # open PRs and those merged in the last week
beagle agent -j recap -p pr=acme/widgets#42   # or just one
```

Then fill in the "Your context" section of
`~/.config/agentd/manifests/recap/prompts/recap-write/00-recap.md`: where
your docs and code checkouts live and how ticket keys become links. Recaps
are far better when the agent can read the code around a change. Add a
`schedule:` to `recap.yaml` to run it every morning, and with `beagle serve`
up each finished recap reaches the phone. Details:
[Recaps written for you](../recap/tui/README.md#recaps-written-for-you).

### Run one chat over every project (crew)

```text
 you ──▶ manager (Rex window "manager") ──start/stop──▶ lead-alpha · lead-beta (one per scout project)
            │ reads beagle crew --json                      │ light workers, beagle crew worker run
            ▼                                               ▼
          scout ◀──────────── every lead logs and blocks its own tasks ──── push: "■ Needs you"
```

You talk to one chat, the manager. Every open scout project gets a lead: a
long-lived Claude Code session in the project's folder, in its own Rex
window labelled with its current task. Models, folders, brains and limits
come from `~/.config/beagle/crew.toml`. One-time setup, then daily use:

```sh
beagle crew config check                 # after writing ~/.config/beagle/crew.toml
cd ~/code/alpha && claude                # once per project folder: accept "trust this folder", /exit
beagle crew watch install                # the watcher (launchd): labels, crash resume, retire, worker stops
beagle crew manager                      # the chat; ask it "what's going on?" or "start a lead for alpha"
beagle crew                              # the same status in a terminal: leads, tasks, Waiting on you
beagle crew stop --all                   # the kill switch; beagle crew unstop to allow starts again
beagle crew audit --since 1d             # everything crew did, and who asked
```

Anything risky a lead wants, Claude Code asks in that lead's window: answer
there (`beagle crew lead alpha` focuses it). A block reaches the phone like
any scout block. Leads write brain notes only through crew (it needs
`gitleaks`), and run sandboxed workers only through `beagle crew worker`.
In a chat crew didn't start, the `/crew` skill (`scripts/skills/install.sh
crew` from a checkout) makes it the manager. Details:
[`crew/README.md`](../crew/README.md).

### Hand an incident to the agent and hear back

```sh
beagle rca new checkout-timeouts --title "Checkout times out under load"
# in Claude Code: /beagle investigate checkout-timeouts
beagle rca                                   # watch the write-up appear; review it
beagle rca status checkout-timeouts agent    # hand off: the rca agent daemon takes it
```

The rca agent daemon (`beagle rca agent install`) implements the
remediation and opens a fix PR. The phone gets "An RCA fix PR is open", or
"The RCA agent gave up" with its reason. Review the PR with `beagle recap`
or Tandem before anything merges.

## 15. Troubleshooting

Each tool has its own table; this one covers what crosses tools.

| Symptom | Cause | Fix |
|---|---|---|
| The app can't find the Mac | Tailscale is off on the phone, or the Mac is asleep | Turn Tailscale on, on the phone; `beagle serve status` on the Mac |
| "certificate isn't trusted or has expired" | `tailscale cert` certificates last 90 days | Re-run the `tailscale cert` command ([§7](#7-your-mac-as-a-server-beagle-serve-over-tailscale)), then `beagle serve install` |
| "rejected this phone's token" | The token was rotated | `beagle serve pair`, then pair again in the app |
| No pushes after `brew upgrade` | The new binary can't read the Keychain items | `beagle serve secrets sync`, then `beagle serve install` |
| `beagle serve status` shows 0 phones | Notifications aren't on in the app, or the phone was unpaired | The gear → Notifications → Turn on notifications |
| Pushes stopped overnight | The Mac slept, or serve stopped with server mode | Events older than 10 minutes are dropped. Use `beagle server-mode on -t <hours>` |
| The phone shows an empty or wrong store | serve kept the store variables from when you ran `install` | Re-run `beagle serve install` from a shell where `beagle scout root` is right |
| serve doesn't start at login | Server mode manages it | `beagle server-mode on` starts it; `beagle serve install` hands it back to login |
| The Mac never sleeps after a reboot | A `--lid` session's setting outlived it | `beagle doctor` or `beagle server-mode status` offers to fix it |
| `beagle server-mode extend` says "unknown command" | Your `beagle` is older than 0.18.0 | `beagle update` |
| No Rex pushes | The hook isn't wired, or runs outside a Rex pane | Check `~/.claude/settings.json` ([§13](#13-rex)); test with `BEAGLE_EVENTS=0` ([§12](#12-beagle-events-emit)) |
| Tapping a Rex session says "Couldn't open Shortcuts" | No shortcut named exactly "Open Rex" | Make it ([§13](#13-rex)) |
| Xcode: signing or provisioning errors | A free team, or no Team on the extension target | A paid team, picked on both targets ([§9](#9-the-iphone-app-from-source)) |
| A crew lead's `stop` or retire waits out its timeout | The lead's shell finds an older `beagle` on your login `PATH` | `command -v beagle` in a new terminal; `beagle update` or remove the old copy ([`crew/README.md`](../crew/README.md#troubleshooting)) |
| `beagle doctor` lists old binaries | Standalone tools still on `PATH` | Uninstall them ([`beagle/README.md`](../beagle/README.md#switching-from-the-standalone-tools)) |

More: [`beagle/README.md`](../beagle/README.md#troubleshooting),
[`beagle/serve/README.md`](../beagle/serve/README.md#troubleshooting),
[`ios/README.md`](../ios/README.md#troubleshooting),
[`agent/README.md`](../agent/README.md#troubleshooting),
[`scout/README.md`](../scout/README.md#troubleshooting),
[`crew/README.md`](../crew/README.md#troubleshooting).
