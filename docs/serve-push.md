# Push notifications: Mac → Apple → phone (design)

> **Status: built.** Every step in [Build order](#build-order) is in: the
> event spool, phones and settings, the
> follower (`utils/src/events.rs`, `scout/tui/src/events.rs`,
> `beagle/serve/src/push/`), the
> APNs sender with `push setup` / `push test` (`push/apns.rs`, `jwt.rs`,
> `cmd.rs`), and the app (`utils/swift/Sources/BeaglePush`,
> `NotificationSettingsSection`, `ios/Beagle/AppDelegate.swift`). Without
> `[push]`, serve logs the notifications it would send.
> The device endpoints are also listed in [`serve-api.md`](serve-api.md).

`beagle scout` already shows a macOS banner when an agent changes a status
(`scout/tui/src/notify.rs`): a task is blocked (with a sound), a project
starts or finishes, a working task goes quiet. `beagle serve` sends the
same events to the Beagle iPhone app as real push notifications. They arrive
while the app is closed, can be switched on or off per tool and per event in
the app, and open the task when tapped.

iOS shows a notification for a closed app only if it arrives through Apple's
Push Notification service (APNs). The Mac can call APNs directly with a
token-auth key (`.p8`) from the Apple developer account. No third-party
server and no relay are involved: the Mac is the provider.

## The flow

```text
 beagle scout task block …            beagle serve (Mac)                    Apple            iPhone
 ─────────────────────────            ─────────────────                     ─────            ──────
 status changes                       follower thread
   │                                    tails the spool ──▶ event
   ├─▶ macOS banner (as today)                               │ for each registered phone:
   └─▶ append one JSON line ──────▶   events/scout.jsonl     │ its settings allow this event?
       (the event spool)                                     ▼
                                      sender thread ──HTTP/2 + JWT──▶ APNs ──▶ banner, sound,
                                        retries, drops dead tokens             tap → the task
 Beagle app ──PUT /v1/devices/{id}──▶ devices.json (0600)
            ──PUT …/notifications──▶  per-tool settings
```

1. **One event source.** The place in scout that builds the macOS banner
   today (`app/status.rs` `notify_event`, and `autopause::sweep`) also
   appends the event to a spool file. The banner and the push share one
   moment and one wording.
2. **`beagle serve` follows the spool.** It matches each new event against
   every registered phone's settings and hands matches to a sender.
3. **The sender calls APNs**, signed with the developer key, and handles
   retries and dead tokens.
4. **The phone** registers its APNs device token and its settings with
   `beagle serve`, over the same tailnet + bearer token as the read API.

## 1. The event spool

`$XDG_STATE_HOME/beagle/events/<tool>.jsonl` (so
`~/.local/state/beagle/events/scout.jsonl`), one JSON object per line:

```json
{"v":1,"id":"5f0c9a2e-…","time":"2026-11-25T18:51:21Z","tool":"scout","kind":"blocked",
 "project":"rate-limit-the-api","project_title":"Rate-limit the public API",
 "task":"03-open-pr","task_title":"Open the PR",
 "title":"Scout · rate-limit-the-api","subtitle":"■ Needs you: 03-open-pr · Open the PR",
 "body":"Push branch fix-retry and open a PR?",
 "link":"beagle://scout/projects/rate-limit-the-api/tasks/03-open-pr"}
```

- **`kind`** is one of scout's notification events, in the names
  `scout.toml` already uses: `blocked`, `project_started`, `project_done`,
  `task_done`, `task_started`, `task_paused`. `task`/`task_title` are `null`
  for project events.
- **The text is rendered once, by scout.** `title`/`subtitle`/`body` are
  exactly the macOS banner's (`notify::build`, without the config filter).
  `beagle serve` doesn't need scout's wording rules, and the phone and the
  Mac say the same thing.
- **Every event is written**, whatever `scout.toml`'s `notify` and
  `[notify_events]` say: those switches are for the Mac's banners. The phone
  has its own settings (section 2). `BEAGLE_EVENTS=0` turns the spool off
  (tests). `SCOUT_NOTIFY=0` still only silences banners.
- **Append-only, never fails the command.** It is one `O_APPEND` write of
  one line, under 4 KiB (`body` is cut to 1,000 characters), so concurrent
  agents don't interleave. Any error is ignored, like a banner that fails to
  show.
- **Bounded.** When the file passes 1 MiB, the writer renames it to
  `<tool>.jsonl.1` (replacing the old one) before appending.
- Why a state-dir file and not the scout store: the store is often a git
  repo the user pushes, and events are machine-local noise. A file is
  something the CLI can write without a daemon, and `beagle serve` can
  follow it without linking into every command.

**Following it.** A `beagle serve` thread polls the spool every 2 seconds.
It keeps a cursor (file identity + byte offset) in
`~/.local/state/beagle/serve/push-cursor.json`.

- It reads only whole lines and skips any it can't parse, with one log line.
- On rotation it finishes the renamed file first.
- On first start, or after a cursor loss, it starts at the end of the file,
  so old events are never replayed.
- After downtime it delivers missed events up to **10 minutes** old and
  drops the rest. A Mac that slept overnight doesn't wake the phone with a
  burst of stale news.

## 2. Phones and their settings: the first write endpoints

The read API stays exactly as it is. These are the only non-`GET` routes,
under the same rules: tailnet only, HTTPS, `Authorization: Bearer <token>`,
the same error body.

| Method + path | What it does |
|---|---|
| `PUT /v1/devices/{device}` | Register or refresh a phone (idempotent) |
| `DELETE /v1/devices/{device}` | Forget a phone (the app calls it when you remove the Mac) |
| `GET /v1/devices/{device}/notifications` | Its settings, plus the catalog of tools and events |
| `PUT /v1/devices/{device}/notifications` | Replace its settings |
| `POST /v1/devices/{device}/test` | Send one test push to it now |

`{device}` is an install id the app makes once: a random UUID kept in its
Keychain. It stays stable across APNs token changes and app updates.

**Register** (the app calls it on every launch once it has an APNs token,
since tokens can change):

```http
PUT /v1/devices/9b1d…-uuid
Content-Type: application/json

{ "apns_token": "a1b2c3…hex…", "environment": "development",
  "topic": "dev.beagletools.beagle", "name": "iPhone", "mac_label": "Studio" }
```

- `mac_label` (optional) is the phone's name for this Mac, used as the
  label in its pushes (`beagle.machine.label`, [section 3](#3-sending-through-apns)).
  A registration without it clears it.

- `topic` is the app's bundle ID, which APNs needs as `apns-topic`. The
  app sends its own (`Bundle.main.bundleIdentifier`), so a developer
  building under a local bundle-ID override needs no server config.
- `environment` is `development` for Xcode installs (the APNs sandbox) or
  `production` for TestFlight/App Store builds. The app sends a build-time
  value. If APNs answers `BadDeviceToken`, the sender tries the other host
  once and stores the one that worked (section 3).
- Answers `200` with the device's settings document (below), or `201` the
  first time.

**Settings** (`GET` answers this; `PUT` takes the `settings` part):

```json
{
  "settings": {
    "scout": { "enabled": true,
               "events": { "blocked": true, "project_started": true, "project_done": true,
                           "task_done": false, "task_started": false, "task_paused": true } }
  },
  "catalog": [
    { "tool": "scout", "name": "Scout", "events": [
      { "kind": "blocked", "label": "A task is blocked (needs you)", "default": true, "sound": true },
      { "kind": "project_started", "label": "A project starts", "default": true, "sound": false },
      { "kind": "project_done", "label": "A project is done", "default": true, "sound": false },
      { "kind": "task_done", "label": "Every finished task", "default": false, "sound": false },
      { "kind": "task_started", "label": "Every task an agent picks up (noisy)", "default": false, "sound": false },
      { "kind": "task_paused", "label": "A working task went quiet", "default": true, "sound": false } ] }
  ]
}
```

- **Defaults mirror the tool's own.** A new phone gets scout's
  `NotifyEvents::default()`: blocked, project started, project done and
  task paused on; task done and task started off. The catalog's labels
  and defaults come from the tool's crate, so the app and the Mac never
  disagree on what an event is called.
- The app draws its settings screen from `catalog`, so a new tool's
  events show up without an app change to the list.
- `PUT …/notifications` replaces the whole `settings` object. An unknown
  tool or kind, or a non-boolean, is `400`. A tool missing from the object
  keeps its defaults — except a tool that is turned off (below), which
  keeps what was saved.

**Tools that are turned off** (`beagle features off <tool>`, or the app's
Settings → Features; `serve-api.md`, "Features"). `beagle serve` re-reads
`features.toml` when it changes, on each request and each push round:

- The follower still reads an off tool's spool, so its cursor moves on,
  but each of its events is dropped with one log line (`push: rca
  fix_pr_opened skipped (rca is off)`). Turning the tool on sends only
  what happens after; nothing written while it was off arrives later.
- `catalog` leaves off tools out, so the app's Settings → Notifications
  hides them. `settings` still lists them as saved.
- A phone's stored settings for an off tool are kept: a `PUT
  …/notifications` that leaves the tool out (because the app doesn't show
  it) keeps the saved value instead of resetting it to the defaults, so
  turning the tool on brings back the phone's choices.
- Server mode is core and always pushes. `beagle events emit --tool
  <off tool>` writes nothing in the first place (exit 0).

**Storage.** `~/.local/state/beagle/serve/devices.json`, mode `0600`,
written atomically:

```json
{ "devices": { "9b1d…": { "apns_token": "…", "environment": "development",
  "topic": "dev.beagletools.beagle", "name": "iPhone", "registered": "…",
  "last_seen": "…", "settings": { … }, "mac_label": "Studio" } } }
```

`mac_label` is left out when the phone sent none, so a `devices.json`
written before it existed still loads.

`beagle serve pair --rotate`, which already logs every phone out, also
clears it.

**Validation**

- Request bodies are JSON (`Content-Type: application/json`) with
  `Content-Length` and at most 16 KiB. Chunked bodies are refused.
- Unknown fields are `400`.
- `apns_token` is 64–200 hex characters.
- `environment` is `development` or `production`.
- `topic` is a reverse-DNS id of at most 155 characters.
- `name` is at most 64 printable characters; so is `mac_label`, when sent.
- At most 10 devices; registering an 11th is `409 too_many_devices`.

| New status | `code` | When |
|---|---|---|
| 201 | — | A device registered for the first time |
| 204 | — | `DELETE` done (also when it was already gone) |
| 404 | `not_found` | `GET`/`PUT …/notifications` or `test` for an unknown device |
| 409 | `too_many_devices` | Registering an 11th phone |
| 415 | `unsupported_media_type` | A body that isn't JSON |
| 503 | `push_not_configured` | `test` while `[push]` isn't set up |

The request log line stays as it is (never the body). It logs device ids,
never APNs tokens.

## 3. Sending through APNs

**Config.** A new table in `~/.config/beagle/serve.toml` (already `0600`):

```toml
[push]
team_id = "ABC123DEFG"                                   # your Apple developer Team ID
key_id  = "KEY1234567"                                    # the APNs key's Key ID
key     = "~/.config/beagle/serve/AuthKey_KEY1234567.p8"  # the key Apple let you download once
```

- No `[push]` table means push is off. The device endpoints still work, so
  the app can be set up first. `beagle serve status` and `beagle doctor` say
  whether push is configured.
- `beagle serve` refuses a `.p8` readable by group or others, naming the
  `chmod 600` to run.
- `beagle serve push setup --key <file> --key-id <id> --team-id <id>`
  checks the key parses, copies it to `~/.config/beagle/serve/` with mode
  0600, and writes the table.

**Auth.** The sender signs an ES256 JWT with `ring` (already in the lockfile
through rustls):

- header `{"alg":"ES256","kid":<key_id>}`
- claims `{"iss":<team_id>,"iat":<now>}`

It reuses one token for 50 minutes: APNs rejects tokens older than an hour
and throttles ones refreshed more often than every 20 minutes. It refreshes
early on `403 ExpiredProviderToken`.

**Transport.** APNs speaks only HTTP/2:

- host `api.sandbox.push.apple.com` (development) or `api.push.apple.com`
  (production), port 443
- request `POST /3/device/<apns_token>`

The sender uses `reqwest` (already used in the workspace) with its `http2`
feature, adding the `h2` crate, on a current-thread tokio runtime in its
own thread. That is the same pattern tandem's review TUI uses: the rest of
`beagle serve` stays synchronous. (Shelling out to macOS `curl --http2`
would add no crate, but it would put the JWT on a command line and make the
responses harder to test.)

**Request**

| Header | Value |
|---|---|
| `authorization` | `bearer <jwt>` |
| `apns-topic` | the device's `topic` |
| `apns-push-type` | `alert` |
| `apns-priority` | `10` for `blocked` and server mode's `ending_soon`, `5` otherwise |
| `apns-expiration` | now + 15 min for server mode's `ending_soon`, now + 24 h for `blocked`, now + 1 h otherwise |
| `apns-id` | the event's `id` |
| `apns-collapse-id` | Rex only: `rex-<session id>` (`rex-<FNV-1a hash>` past 64 bytes), so Notification Center keeps only a session's latest push |

```json
{ "aps": { "alert": { "title": "Scout · rate-limit-the-api",
                      "subtitle": "■ Needs you: 03-open-pr · Open the PR",
                      "body": "Push branch fix-retry and open a PR?" },
           "thread-id": "scout-rate-limit-the-api",
           "mutable-content": 1,
           "sound": "default" },
  "beagle": { "tool": "scout", "kind": "blocked",
              "link": "beagle://scout/projects/rate-limit-the-api/tasks/03-open-pr",
              "machine": { "id": "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f", "label": "Studio" } } }
```

- Title, subtitle and body are the macOS banner's, as in the spool.
- `thread-id` groups a project's notifications on the lock screen, as the
  banner's `group` does on the Mac.
- `mutable-content` hands every push to the app's notification service
  extension first, which shows it with the sending tool's icon
  (`beagle.tool`). An app without the extension shows the push unchanged.
- `sound` is present only for `blocked`, the same rule as the Mac's.
  `interruption-level` is left at its default. Time-sensitive alerts need
  an extra entitlement, which is not worth it in v1.
- `beagle.machine` names the sending Mac, for a phone paired with several
  ([`multi-mac.md`](multi-mac.md)): `id` is the Mac's id from `/v1/version`,
  `label` the phone's `mac_label` for it, else the Mac's `host`. The id is a
  random UUID made once in `~/.local/state/beagle/serve/machine-id` (mode
  `0600`); a Mac that could not load it sends no `machine`. Test pushes
  carry it too.
- The payload stays under APNs' 4 KiB limit: `body` is already capped, and
  the encoder cuts it further if a long title would push past 4 KiB.

**Responses**

| APNs answer | What the sender does |
|---|---|
| `200` | Done; log one line: time, tool, kind, device id, `apns-id` |
| `400 BadDeviceToken` | Try the other environment once. If that works, store it on the device; else drop the device's token (the app re-registers on next launch) |
| `410 Unregistered` | The app was deleted or notifications revoked: remove the device |
| `403 ExpiredProviderToken` | New JWT, retry once |
| `403 InvalidProviderToken` and other `403`s | Config problem: log it loudly (`beagle serve status` shows the last error), don't retry |
| `413`, other `400`s | Log and drop the event (a bug on our side) |
| `429`, `5xx`, connection errors | Retry after 1 s, 4 s and 16 s, then drop |

Sends are sequential from one queue, with one HTTP/2 connection kept open
while there is work. That is a handful of pushes a day for one user, so no
batching. Nothing logs an APNs token or the JWT; a device appears only by
its id.

**Test command:** `beagle serve push test [--device <id>]` sends "Beagle ·
test push" to every registered phone, or one, and prints APNs' answer for
each. `POST /v1/devices/{id}/test` does the same for the app's "Send a test
notification" button.

## 4. The app

This is how the app side works today (it shipped in #88).

- **Capability.** The Beagle target has the Push Notifications and
  Communication Notifications capabilities: a committed `Beagle.entitlements`
  with `aps-environment = development` and
  `com.apple.developer.usernotifications.communication`. Signing stays
  automatic with no team committed; you pick a (paid) Team locally on both
  the app and the `BeagleNotificationService` extension. Automatic signing
  turns Push on for the App ID when the profile is made. TestFlight/App
  Store archives are re-signed with `production`.
- **The extension.** `BeagleNotificationService` runs on every push and
  shows it as a communication notification from its tool, with the tool's
  icon. With `beagle.machine`, the bold line starts with the Mac's label
  ("Studio · rate-limit-the-api") and the conversation is per Mac, so the
  same project on two Macs stays in two threads. A local bundle-ID override must change both targets: the
  extension's ID is the app's plus `.NotificationService`.
- **Asking.** Never at launch. Settings → Notifications shows "Turn on
  notifications". Tapping it calls
  `UNUserNotificationCenter.requestAuthorization([.alert, .sound])`. If
  the user said no before, it offers "Open iOS Settings" instead.
- **Registering.** When authorized, the app calls
  `registerForRemoteNotifications()` on every launch (through a
  `UIApplicationDelegateAdaptor`). The token callback sends
  `PUT /v1/devices/{install id}` to every paired Mac, with `mac_label`
  (your name for that Mac) only to a Mac whose `/v1/version` has `machine`;
  a rename registers again. A failure shows on the Notifications
  screen and is retried next launch; it never blocks the app.
- **Settings screen.** One section per tool from `catalog`: a master toggle
  plus one toggle per event, labelled as the catalog says, mirroring
  `scout.toml`'s `[notify_events]`. Changes `PUT` the settings right away.
  There is also a "Send a test notification" button. Lives in BeagleUI
  (`NotificationSettingsSection`) next to `MacDetailView`, so every tool's
  screens share it. It shows the Mac selected in the menu at the top of
  home; each Mac keeps its own settings.
- **Tap → the task.** A `UNUserNotificationCenterDelegate` reads
  `beagle.link` and sends it through the same path as `onOpenURL`. A push
  from another paired Mac (`beagle.machine.id`) first switches the app to
  that Mac.
  - `beagle://scout/projects/<id>/tasks/<task>` sets the navigation stack
    to home → Scout → project → task. `…/projects/<id>` stops at the
    project.
  - The home screen's tool registry routes the link by its first segment,
    so each tool owns its own link shapes.
  - The app shows banners while it is in the foreground too.
- **Remove** (Settings → Macs → a Mac) sends `DELETE /v1/devices/{id}` to
  that Mac first (best effort), then forgets its token, so it stops pushing
  to a phone that left.

## 5. Other tools later

Push isn't scout-specific. A tool joins by:

1. writing its events to `events/<tool>.jsonl` in the same shape (its own
   `kind` names, its own `link` shape), and
2. giving `beagle serve` its catalog entry (kinds, labels, defaults, which
   kinds play a sound) from its crate, as scout's comes from
   `NotifyEvents`.

Rex joined this way (below), writing its spool through `beagle events
emit` since it has no crate here. agentd joined from its crate
([agentd](#agentd): failed and timed-out runs), and so did the RCA agent
([RCA](#rca): a fix PR opened, or the agent gave up). Server mode's spool
is written by `beagle serve` itself (about to end) and by `beagle
server-mode` ([Server mode](#server-mode): stopped, not ready),
Tandem's review queue's from its crate ([Tandem](#tandem): a queued review
is ready, or failed), Standup's by `beagle standup done`
([Standup](#standup): a report is ready), and Recap's from its crate
([Recap](#recap): a PR merged or closed, new comments, or a write-up is
ready), and the sandbox's from its crate ([Sandbox](#sandbox): a run is
blocked, done, or failed).

The app needs no list change: the catalog drives the settings screen, and
the tool's module handles its `link`.

## Rex

Rex (a terminal multiplexer) is the first tool that joins from outside the
repo. Until Rex sends its own notifications, a Claude Code hook in a Rex
session runs `beagle events emit` when the agent finishes or needs you, and
the phone gets a push. It is a stopgap: small, and easy to remove.

**Kinds** (the app's Rex section; thread-id and `apns-collapse-id`
`rex-<session id>`, so a session's newer push replaces its older one in
Notification Center):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `blocked` | An agent needs you | on | yes | 10, kept 24 h |
| `done` | An agent finished | on | no | 5 |
| `notification` | Every other agent notification (noisy) | off | no | 5 |

`working` (the agent went back to work: emit it from the prompt-submit
hook) is a **state-only** kind: `beagle events emit` accepts it and writes
it to the spool, but it never pushes. It is not in the catalog
(`ToolCatalog::state_kinds`, `push::rex::STATE_KINDS`), so
`GET /v1/devices/{id}/notifications` has no switch for it, a settings `PUT`
naming it is `400`, and `settings::allows` always says no. Its only effect
is on `GET /v1/rex/sessions` ([`serve-api.md`](serve-api.md#rex)): a
session whose latest `done`/`blocked`/`working` event is `working` drops
off the list.

Phones registered before Rex existed get these defaults: stored settings
are completed against the catalog whenever they are read.

**Fields.** The same record as scout's (section 1), plus an optional `rex`
object that older readers ignore and other tools never write:

```json
{"v":1,"id":"0b6c1a52-…","time":"2026-12-08T10:00:00Z","tool":"rex","kind":"blocked",
 "project":"session:01a251ad-…","project_title":"api",
 "task":null,"task_title":"tests",
 "title":"Rex · api","subtitle":"■ Needs you: tests",
 "body":"Allow edit to src/lib.rs?",
 "link":"beagle://rex/sessions/session%3A01a251ad-…",
 "rex":{"block":"block:01a2…","host":"laptop"}}
```

- `project` is the Rex session id, `project_title` the session name,
  `task_title` the tab or window name (`null` when there is none); `task`
  is always `null`.
- `body` is the last lines of the pane's output: escape sequences and
  control characters are stripped and only the last 1,000 characters are
  kept (marked with a leading `…`).
- `rex.block` (the output block) and `rex.host` (which machine) are each
  left out when not given; `rex` is left out when neither is.

**Writing one.** `beagle events emit` (exit 2 on a usage error, including
an unknown tool or kind; 1 if the spool can't be written):

```sh
# In the hook: $session, $name, $tab and $block come from Rex; the pane's
# last lines arrive on stdin.
tail -n 20 "$output" | beagle events emit --tool rex --kind blocked \
  --project "$session" --project-title "$name" --task-title "$tab" \
  --rex-block-id "$block" --body -
```

| Flag | Default |
|---|---|
| `--tool`, `--kind`, `--project` | required; tool and kind must be in the push catalog (or Rex's `working`) |
| `--project-title` | empty (the title then shows the session id) |
| `--task-title` | none |
| `--title` | `Rex · <session name>` |
| `--subtitle` | `■ Needs you` / `✔ Done` / `● Working` / `● Notification`, then `: <tab>` when there is one |
| `--body <text>` or `--body -` (stdin) | empty; for Rex, cut to one line of at most 120 characters (the first line that says something, without Markdown marks), since tapping the push opens Rex |
| `--link` | `beagle://rex/sessions/<session id, percent-encoded>` |
| `--rex-block-id`, `--rex-host` | left out |

`BEAGLE_EVENTS=0` checks the arguments and writes nothing. The id is a
fresh UUID, the time RFC 3339 UTC, and the line is one `O_APPEND` write
through the same code scout uses (`beagle_utils::events`).

**In the app.** The Rex screen lists each session's current state from
`GET /v1/rex/sessions` (only sessions that are done or need you). Tapping
one switches to the Rex iOS app; the Mac isn't called.
`beagle://rex/sessions/<id>` opens that session's events, which the
app reads from `GET /v1/rex/events?session=<id>`
([`serve-api.md`](serve-api.md#rex)): newest first, at most 50, from
`rex.jsonl` and `rex.jsonl.1`.

**Limits.** Pushes go out only while the Mac is awake and `beagle serve`
runs. An event more than 10 minutes old when serve reads it is dropped
(section 1), so a Mac that slept doesn't send it late.

## agentd

agentd (`beagle agent`) pushes when a run ends `failed` or `timedout`, so
a broken job reaches the phone without opening the app. The record and the
catalog live in `agent_core::push`; the daemon writes it
(`agent/daemon/src/push.rs`) right after the run's final state is
committed, at the same three places as the macOS banner: the monitor's
timeout, the monitor seeing the session end, and the spawner failing a run
that never started.

**Kinds** (the app's Agent section; thread-id `agent-<project>`):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `run_failed` | A run failed or timed out | on | yes | 5 |

**Fields.** The shared record, in `events/agent.jsonl`:

```json
{"v":1,"id":"6a1f…","time":"2026-12-08T10:00:00Z","tool":"agent","kind":"run_failed",
 "project":"ops","project_title":"ops",
 "task":"triage-20261208095700-0a1b2c3d","task_title":"triage",
 "title":"Agent · ops/triage","subtitle":"✖ Failed after 3m",
 "body":"Exited with code 1.",
 "link":"beagle://agent/runs/triage-20261208095700-0a1b2c3d"}
```

- `project` / `project_title` are the agent's project, `task` the run id,
  `task_title` the agent's name.
- `subtitle` is `✖ Failed after <duration>`, `⏱ Timed out after
  <duration>`, or `✖ Failed to start` for a run that never spawned.
- `body` is the run's own announcement (`$AGENTD_DATA_DIR/notify.txt`,
  the macOS banner's text, cut to 240 characters) when it wrote one, else
  a fixed line: `Exited with code N.`, `Stopped at its time limit.`, `It
  never started; the run's log says why.` or `Its session ended without an
  exit code.` Never log lines, params, the environment or setup errors.
- `link` opens the run's detail in the app (`beagle://agent/runs/<id>`).

**When it's written.**

- Every failed or timed-out run, whatever the daemon-wide `--notify`
  policy says: that switches the Mac's banners, and the phone has its own
  settings. An agent whose manifest says `notify: off` stays silent on the
  phone too.
- A noop poller (`noop_retention_minutes`) that times out without writing
  `notify.txt` is skipped, as for the banner: almost always a
  slept-through poll that the next tick retries.
- **Once per run.** Before appending, agentd checks `agent.jsonl` and
  `agent.jsonl.1` for a record naming the run, so a run finalized again
  (a daemon restart in the middle) doesn't push twice. serve's cursor
  sends each line once.
- Best effort: the write never fails or delays the run, and
  `BEAGLE_EVENTS=0` turns it off.

## RCA

The RCA agent (`beagle rca agentd`, which fixes RCAs marked `agent` in a
worktree and opens a PR) pushes when it opens a fix PR and when it gives
up on an RCA, so neither waits for someone to open the RCA. The record and
the catalog live in `beagle_agent::push` (`rca/lib/agent/src/push.rs`);
the orchestrator (`rca/lib/agent/src/orchestrator/mod.rs`) writes it.

**Kinds** (the app's RCA section; thread-id `rca-<rca id>`):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `fix_pr_opened` | An RCA fix PR is open | on | no | 5 |
| `gave_up` | The RCA agent gave up | on | yes | 5 |

**Fields.** The shared record, in `events/rca.jsonl`:

```json
{"v":1,"id":"6a1f…","time":"2026-12-08T10:00:00Z","tool":"rca","kind":"fix_pr_opened",
 "project":"2026-12-08-payments-api-oom","project_title":"Payments API OOM",
 "task":null,"task_title":null,
 "title":"RCA · Payments API OOM","subtitle":"✔ Fix PR opened",
 "body":"https://github.com/acme/widgets/pull/7",
 "link":"beagle://rca/2026-12-08-payments-api-oom"}
```

- `project` is the RCA's id, `project_title` its title (the id when it
  has none); `task` and `task_title` are always `null`.
- `subtitle` is `✔ Fix PR opened` or `✖ Gave up after N attempts`.
- `body` is the PR's URL, or the last attempt's error cut to 240
  characters (`It stopped without saying why.` when it is empty). Never the
  session's log, the prompt or `remediation.md`.
- `link` is `beagle://rca/<id>`; a tap opens that RCA in the app's RCA
  screens.

**When it's written.**

- `fix_pr_opened`: once the PR is open, after the agent attaches it to the
  RCA and moves the RCA to `final-review`; it is written even when that
  bookkeeping fails, since the PR is open either way.
- `gave_up`: when a job fails at its attempt cap and is marked `failed`.
  A failure below the cap returns the job to `pending` and pushes nothing.
- Each job ends once, so each gets one record; an RCA handed back to the
  agent later is a new job and may push again.
- Best effort: the write never fails or delays the job, and
  `BEAGLE_EVENTS=0` turns it off.

## Server mode

`beagle server-mode on -t <hours>` ends on a timer, and when it ends the
Mac sleeps and the phone loses it. So 15 minutes before, the phone gets a
push it can act on: tapping it opens the extend sheet, which calls `POST
/v1/server-mode/extend` (`docs/serve-api.md`). It also hears when server
mode stops, and when `on` finished with problems.

**Kinds** (the app's Server mode section, catalog `tool` `server-mode`,
`name` `Server mode`; thread-id `server-mode-session`):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `ending_soon` | Server mode is about to end | on | yes | 10, kept 15 min |
| `stopped` | Server mode stopped | on | no | 10, kept 15 min |
| `not_ready` | Server mode started with problems | on | yes | 10, kept 15 min |

**Fields.** The shared record, in `events/server-mode.jsonl`:

```json
{"v":1,"id":"0d3e…","time":"2026-12-08T17:11:00Z","tool":"server-mode","kind":"ending_soon",
 "project":"session","project_title":"Server mode","task":null,"task_title":null,
 "title":"Server mode · ends in 15 min","subtitle":"",
 "body":"Mac sleeps at 17:26 — tap to give it more time",
 "link":"beagle://server-mode/extend"}
```

- `title` is `Server mode · ends in <N> min`, N the minutes left rounded
  up: 15 normally, fewer when serve only saw the session late (it started
  with less than 15 minutes, or serve was restarted inside the window).
- `body` gives the end in the Mac's local time, `HH:MM` (`HH:MM UTC` if
  `date` fails). `subtitle` is empty; `project` is always `session`.
- `link` is always `beagle://server-mode/extend`: the app opens home with
  the server-mode card's extend sheet up.
- The APNs payload carries `"beagle": {"tool": "server-mode", "kind":
  "ending_soon", "link": "beagle://server-mode/extend"}` like every push,
  so the notification service extension can draw server mode's icon.
- `stopped` and `not_ready` are the same record, built by the same code
  (`beagle_serve::push::server_mode::{stopped, not_ready}`), with `link`
  `beagle://server-mode` (the server-mode card, no sheet):
  - `stopped`: title `Server mode · stopped`, body `Ran for 8h00m — the
    Mac can sleep again` (how long the session ran).
  - `not_ready`: title `Server mode · not ready`, body the first ✗ line of
    `on`'s checklist, for example `beagle serve: stopped — …`.

**Who writes them.** `beagle server-mode` writes its own two, to the same
spool:

- `stopped`: `off` (by hand, or the timer at the end) writes it when a
  session was on, before it stops `beagle serve`, then waits 5 seconds
  (more than serve's 2-second spool poll) so serve sends it first. When
  server mode didn't start serve, serve keeps running and there's no wait.
- `not_ready`: `on` writes it when its checklist has a ✗ line.
- A spool that can't be written only costs the push (said on stderr);
  `BEAGLE_EVENTS=0` writes nothing and skips the wait.

`ending_soon` has no process that could write it, so `beagle serve`
does, on its push thread: every 30 seconds it reads server mode through the
same reader as `GET /v1/server-mode`. When a timed session has 15 minutes
or less left (and more than 0), it appends the record to the spool, and the
spool follower delivers it like any tool's within the same round.

**Exactly one per end time.**

- What was sent (the session's `since` and the `until` it warned about) is
  kept in `~/.local/state/beagle/serve/server-mode-alert.json`, written
  before the record, so a restarted serve never sends it twice (a crash in
  between loses the push rather than doubling it).
- An extend re-arms it: once a check sees more than 15 minutes left again,
  the marker is cleared and the new end gets its own push. An extend that
  moved the end by more than 15 minutes re-arms it too, even if serve was
  down at the time. An extend that leaves 15 minutes or less (5 min left,
  +6 min) doesn't.
- A new session (another `since`) gets its own push. A session with no
  end time (only one started by an older `beagle`) never pushes.
- `BEAGLE_EVENTS=0` turns it off; a serve without server mode (not the
  `beagle` binary) never writes it.
## Tandem

Tandem's review queue (`beagle tandem`: a reviewer, usually an agentd job,
claims a queued PR, an agent reviews it, then `ingest` loads the review or
`fail` records why it failed) pushes when a review is ready, when one says
LGTM, and when one failed, so neither waits for someone to open the review TUI. The record
and the catalog live in `tandem_tui::push` (`tandem/lib/queue/src/push.rs`);
`ingest` and `fail` in `tandem/lib/queue/src/jobs.rs` write it. Only the
CLI queue pushes: the Tandem desktop app's own reviews do not.

**Kinds** (the app's Tandem section; thread-id `tandem-<owner/repo#n>`):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `review_ready` | A review is ready | on | no | 5 |
| `review_lgtm` | A review says LGTM | on | no | 5 |
| `review_failed` | A review failed | on | no | 5 |

**Fields.** The shared record, in `events/tandem.jsonl`:

```json
{"v":1,"id":"6a1f…","time":"2026-12-08T10:00:00Z","tool":"tandem","kind":"review_ready",
 "project":"acme/widgets#12","project_title":"acme/widgets#12",
 "task":"9c2e…","task_title":"claude",
 "title":"Tandem · acme/widgets#12","subtitle":"✔ Review ready",
 "body":"Mergeable with suggestions · 3 comments",
 "link":"beagle://tandem/acme/widgets/12"}
```

- `project` and `project_title` are the PR as `owner/repo#n`; `task` is
  the run id `claim` printed and `task_title` the run's agent.
- `subtitle` is `✔ Review ready`, `✔ LGTM` or `✖ Review failed`.
- `body` is the verdict as the review TUI shows it and the comment count,
  (`Mergeable · nothing to review` or `Mergeable · <n> info notes` for an
  LGTM), or the first non-empty line of the error cut to 240 characters (`It
  stopped without saying why.` when there is none). Never the comments,
  the summary or the review context.
- `link` is `beagle://tandem/<owner>/<repo>/<n>`; a tap opens that PR's
  review in the app's Tandem screens.

**When it's written.**

- `review_ready`: once `ingest` has stored the review and marked the run
  succeeded. A review `ingest` refuses (bad lines, a verdict that
  contradicts the comments' severities, an unknown run, or one already
  loaded) pushes nothing.
- `review_lgtm`: in place of `review_ready` when the review is an LGTM
  (verdict `mergeable`, no comment above `info`); `ingest` has already
  marked the PR `done`, so it never waits in the to-review list.
- `review_failed`: once `fail` has marked the run failed, or `claim` has
  failed one itself because its PR could not be fetched.
- Best effort: the write never fails or delays the command, and
  `BEAGLE_EVENTS=0` turns it off.

## Standup

An agent writes a standup report as plain files, so nothing in code knows
when it's finished. `beagle standup done [DATE]` (default today) is that
moment: the agent runs it last, and the phone hears the report is ready.
The record and the catalog live in `standup::push`
(`standup/tui/src/push.rs`).

**Kinds** (the app's Standup section; thread-id `standup-<date>`):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `ready` | Your standup is ready | on | no | 5 |

**Fields.** The shared record, in `events/standup.jsonl`:

```json
{"v":1,"id":"5c0e…","time":"2026-10-27T15:30:05Z","tool":"standup","kind":"ready",
 "project":"2026-10-27","project_title":"Gateway fix in review",
 "task":null,"task_title":null,
 "title":"Standup · 2026-10-27","subtitle":"Gateway fix in review",
 "body":"The gateway fix is in review.",
 "link":"beagle://standup/2026-10-27"}
```

- `project` is the report's date; `project_title` and `subtitle` are its
  headline (`report.toml`'s `title`): without one, `project_title` is the
  date and `subtitle` is empty. `task` and `task_title` are always `null`.
- `body` is the overview's first line of prose (headings, code fences and
  the scaffold's placeholder skipped), cut to 240 characters; with none,
  the ticket count (`3 tickets`). Never a ticket's write-up.
- `link` is `beagle://standup/<date>`; a tap opens that day's report in the
  app's Standup screens.

**When it's written.** Each `beagle standup done` writes one record, so
refreshing a report and running it again pushes again. A date with no
report fails (exit 1) and writes nothing. `BEAGLE_EVENTS=0` turns the
write off; the command still succeeds.

## Recap

Recap (`beagle recap`, one write-up per PR of yours) pushes when a PR
merges or closes, when people leave new comments on it, and when an agent
finishes its write-up. The record and the catalog live in `recap::push`
(`recap/tui/src/push.rs`).

**Kinds** (the app's Recap section; thread-id `recap-<recap id>`):

| Kind | Label | Default | Sound | Priority |
|---|---|---|---|---|
| `pr_closed` | Your PR merged or closed | on | no | 5 |
| `new_comments` | New comments on your PR | on | no | 5 |
| `ready` | A recap is ready | on | no | 5 |

**Fields.** The shared record, in `events/recap.jsonl`:

```json
{"v":1,"id":"9b2c…","time":"2026-12-08T10:00:00Z","tool":"recap","kind":"pr_closed",
 "project":"widgets-12","project_title":"Retry the uploader",
 "task":null,"task_title":null,
 "title":"Recap · acme/widgets#12","subtitle":"Retry the uploader",
 "body":"✔ Merged","link":"beagle://recap/widgets-12"}
```

- `project` is the recap id (`<repo>-<n>`), `project_title` and
  `subtitle` the PR's title (`owner/repo#n` when it has none); `task` and
  `task_title` are always `null`. `title` is `Recap · <owner/repo#n>`.
- `body` is `✔ Merged` or `✖ Closed without merging`; `N new comments`
  (`1 new comment`); or the write-up's first line of prose (headings
  skipped, cut to 240 characters). Never a comment's text or the diff.
- `link` is `beagle://recap/<id>`; a tap opens that recap in the app's
  Recap screens.

**When it's written.** Recap has no daemon: these are written by the
command (or the open TUI) that notices.

- `pr_closed`: when a PR's state in `recap.toml` changes to `merged` or
  `closed`, by `beagle recap sync` or the TUI's poller. Whichever records
  the change first writes the one record; nothing else re-sends it.
- `new_comments`: by a comments sync (`beagle recap comments sync`, or the
  TUI's every 5 minutes and on `r`), at most one per PR per sync, counting
  comments from people other than the PR's author (bots and ignored
  authors don't count) that the previous sync's `threads.json` didn't
  have. A recap's first sync only takes stock.
- `ready`: by `beagle recap done <ID|PR>`, which an agent runs after
  writing `summary.md`. It refuses a missing summary or the untouched
  template, and each run writes one record.
- Best effort: the write never fails or delays the command, and
  `BEAGLE_EVENTS=0` turns it off. A recap `Store` writes events only when
  given an events directory (`Store::with_events`), which only the
  `beagle recap` command does, so tests never touch the real spool.

## Sandbox

The sandbox (`beagle sandbox`, one Claude agent on one plan in a locked
container) pushes when a run stops and needs you, finishes, or fails, so
you can walk away. The record and the catalog live in `sandbox::push`
(`sandbox/tui/src/push.rs`); the runner calls `sandbox::push::notify` at
start and at each stop (`sandbox/docs/design.md`, "Stop reasons").

**Kinds** (the app's Sandbox section; thread-id `sandbox-<id>`):

| Kind | Stop reasons | Label | Default | Sound | Priority |
|---|---|---|---|---|---|
| `blocked` | `blocked_auth`, `critical_command`, `agent_blocked`, `no_progress` | A run is blocked (needs you) | on | yes | 10 |
| `done` | `done` | A run is done | on | no | 5 |
| `failed` | `budget`, `timeout`, or the runner crashed | A run hit a limit or crashed | on | yes | 5 |
| `started` | (a run starts or resumes) | A run starts | off | no | 5 |

`killed` (`beagle sandbox stop`, a signal) sends nothing: you did it.

**Fields.** The shared record, in `events/sandbox.jsonl`:

```json
{"v":1,"id":"3c1d…","time":"2026-12-10T15:00:00Z","tool":"sandbox","kind":"blocked",
 "project":"fix-retry-3f9a","project_title":"Retry the uploader",
 "task":"attempt-1","task_title":null,
 "title":"Sandbox · blocked","subtitle":"fix-retry-3f9a",
 "body":"Needs a login: AWS SSO session expired.\nNext: sign in again (`beagle sandbox auth status`), then `beagle sandbox resume fix-retry-3f9a`.",
 "link":"beagle://sandbox/fix-retry-3f9a"}
```

- `project` and `subtitle` are the sandbox id, `project_title` the plan's
  title (scrubbed like the body unless it is a plan name, which the id
  already shows), `task` the attempt (`attempt-<n>`). `title` is `Sandbox · <kind>`.
- `body` for `blocked` and `failed` is the reason in plain words, the
  stop's own summary when there is one, and the next step. For `done` it
  is the plan's title, how many draft PRs, and the first PR's URL. For
  `started`, the plan's title and the attempt.
- A summary is scrubbed before it lands: terminal escapes and newlines
  gone, anything shaped like a credential (`ghs_…`, `sk-…`, `AKIA…`, a
  JWT, a long letters-and-digits run, `key=value` for token, secret,
  password, key or auth, the word after `Bearer`) replaced with
  `[redacted]`, long paths cut to their last two parts, and the whole cut
  to 120 characters. Never a log, a diff or an environment.
- `link` is `beagle://sandbox/<id>`: a tap opens that run's page in the
  app's Sandbox tool (`GET /v1/sandbox/{id}`).

**When it's written.**

- By the runner: `started` when the loop starts, then one record at the
  stop (step 4 of "What every stop does").
- **Once per kind per attempt.** Before appending, the sandbox checks
  `sandbox.jsonl` and `sandbox.jsonl.1` for a record of the same kind for
  the same sandbox and attempt, so a stop handled twice doesn't push twice;
  a resume (the next attempt) pushes again.
- Best effort: the write never fails or delays the run, and
  `BEAGLE_EVENTS=0` turns it off.

## One-time Apple setup (each developer)

1. **Create the key.** Go to developer.apple.com → Certificates, IDs &
   Profiles → Keys → **+**, tick **Apple Push Notifications service
   (APNs)** and continue. Download `AuthKey_<KEYID>.p8`; Apple lets you
   download it **once**. Note the **Key ID** (on the key) and your **Team
   ID** (Membership details).
2. **Give it to the Mac:**
   `beagle serve push setup --key ~/Downloads/AuthKey_<KEYID>.p8 --key-id <KEYID> --team-id <TEAMID>`,
   then delete the download. The key, key ID and team ID live only in
   `~/.config/beagle/` on the Mac, never in the repo.
3. **Rebuild the app from Xcode** with your local signing. Push is in the
   committed entitlements. If Xcode says the profile lacks Push (for
   example under your local bundle-ID override), open Signing &
   Capabilities, which offers to fix it, or enable Push Notifications for
   that App ID in the developer portal (Identifiers).
4. **On the phone:** Settings → Notifications → Turn on, then "Send a test
   notification". Or run `beagle serve push test` on the Mac.

## Keeping the key in a secret manager

Instead of step 2's key file, the key can live in any secret manager, with
only a copy in the macOS Keychain. Store three secrets in it:

| Name | Value |
|---|---|
| `BEAGLE_APNS_KEY` | the whole `.p8` file, `-----BEGIN PRIVATE KEY-----` to `-----END PRIVATE KEY-----` (real newlines, or `\n` on one line) |
| `BEAGLE_APNS_KEY_ID` | the Key ID |
| `BEAGLE_APNS_TEAM_ID` | the Team ID |

Then give `beagle serve` a command that prints them, as a JSON object or
as `KEY=VALUE` lines (dotenv: `export`, comments, single/double quotes and
multi-line quoted values are fine). With Doppler, for example:

```sh
beagle serve secrets sync --from "doppler secrets download --project <project> --config <config> --no-file --format json"
```

`secrets sync` runs the command with `sh -c` (30 s timeout), keeps only the
three names (everything else it prints is dropped), checks they make a
working key, then deletes and re-creates each as a generic-password item
in the login Keychain (service `dev.beagletools.serve.v2`, account = the
name), saves the command as `[secrets] command` in `serve.toml`, and
restarts the service. The items are written and read through Apple's
`/usr/bin/security`, so every later build of `beagle` reads them without a
dialog: updates keep push on. Then:

- `beagle serve secrets sync` (no `--from`) reruns the saved command, e.g.
  after rotating the key. `beagle serve` also reruns it at startup, in
  the background: the server answers at once with what the Keychain
  already has, and reloads push when the sync finishes (bounded by the
  timeout). If it fails (offline, logged out) the server logs it and keeps
  what the Keychain has.
- `beagle serve secrets status` lists which names the Keychain holds
  (never values), the saved command, and where push config comes from.
- `beagle serve secrets clear` removes the three items.
- `beagle serve status` and `beagle doctor` name the source. They read the
  Keychain without ever showing a dialog. When the only item is one an
  older build stored (below), they say "the push key in the Keychain was
  stored by an older beagle — run `beagle serve secrets sync` once (later
  updates keep it)" instead of waiting for a click.
- `beagle serve install`, run at a terminal, reads any older build's item
  the Keychain won't hand over quietly once more, letting it ask, so its
  "Always Allow" prompt shows while you are there; an item it can read
  moves to the new service.
- `beagle serve` itself reads it the same way: it answers at once with
  push held, loads the key in the background, and turns push on when it
  loads. If the Keychain needs approval, push stays off, the log says so,
  and `beagle server-mode on` shows it as a ✗ and says "Not ready".

**Where the key comes from**, first match wins:

1. `BEAGLE_APNS_*` in the server's environment (e.g. `doppler run --
   beagle serve` in the foreground; launchd's service has no such
   variables),
2. the Keychain items,
3. `[push]` in `serve.toml` (step 2's file).

The first source holding any of the names is used whole: a partial or
broken one turns push off with a log line rather than falling through to
the next, so you never push with a key you didn't mean to use.

**Security notes.**

- Values are never printed or logged; only the names, the source and the
  two ids are. The key stays in the server's memory; with the Keychain it
  is never written to a file by beagle.
- Values reach the Keychain on `/usr/bin/security`'s stdin (`security
  -i`, base64-encoded), never a command line (`security
  add-generic-password -w` there would show them in `ps`).
- Any process running as you can read the items through
  `/usr/bin/security` without a dialog. It could already run `beagle` to
  the same effect.
- The command is run, not stored output: let the secret manager inject or
  print secrets for the pipe, and don't paste `secrets get` output into
  shells, logs or issues.
- Why `/usr/bin/security`: `beagle` is ad-hoc signed, so each build is a
  new app to the Keychain, and an item the Security framework creates
  answers only the build that created it. Apple's tool is the same signed
  program across `beagle` updates, so the items it creates stay readable.
- Builds before this kept the items under `dev.beagletools.serve` through
  the framework. The build that made them moves them to
  `dev.beagletools.serve.v2` on its first read; a newer build can't read
  them, so after the first update to this version run `beagle serve
  secrets sync` once (the serve log says "the push key in the Keychain was
  stored by an older beagle …"). The sync also removes the old items.
  After that, updates keep the key. If a sync stops part way it names the
  item it stopped at; run it again.
- Off macOS there is no Keychain: use the environment or `[push]`.

## Build order

All four steps are done; each was one PR that left everything working:

1. **Events + devices** (serve and scout): the spool writer in scout, the
   follower, `devices.json`, the five device routes (with `test` answering
   `503 push_not_configured`), the catalog from scout's crate. Testable
   without Apple: a fake sender records what it would send.
2. **The APNs sender:** `[push]` config, `push setup`, JWT signing (tested
   against a known key and vector), the payload builder, response handling
   (table-driven tests against a fake HTTP/2 server or a mocked transport),
   `push test`.
3. **The app:** entitlements, permission, registration, the settings
   section in BeagleUI, tap routing, Unpair → `DELETE`. UI tests against the
   in-app demo server, which gains the device routes.
4. **The key** (one-time Apple setup, above), then an end-to-end check on the phone.

## Out of scope for v1

- Badges, quiet hours, and per-project mute.
- Time-sensitive or critical alerts.
- Rich notifications (images) and actions on the banner (for example
  "Mark unblocked"). Actions would be the first phone-side *writes* to a
  tool's store, so they need their own design.
- Delivery when the Mac is asleep or `beagle serve` is down. Events wait up
  to 10 minutes, then are dropped (section 1).
