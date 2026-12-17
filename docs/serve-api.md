# `beagle serve` API (v1)

`beagle serve` answers read-only JSON over HTTPS so a phone app can show what
the beagle TUIs show: scout projects, RCAs, PR recaps, standups, Tandem
reviews, agentd's jobs and runs, and `beagle sandbox` runs. It reads each store through that tool's
own crate, the same way `beagle <tool>` does, so the phone sees exactly what
the terminal sees.

Nothing here writes to a tool's store. Posting comments, approving PRs and
changing statuses stay on the Mac in v1. The exceptions are the
[device API](#devices-push-notifications) (phones register for push
notifications and keep their settings on the Mac), extending
[server mode](#post-v1server-modeextend), and
[turning a tool on or off](#put-v1featurestool). Push is specified in
[`serve-push.md`](serve-push.md).

## Transport

```text
 phone (Tailscale)  ──HTTPS + Bearer token──▶  beagle serve (Mac, Tailscale IP)
                                                 │ reads the same stores as
                                                 ▼ beagle scout/rca/recap/…
```

- **Tailscale only.** The server binds to the Mac's Tailscale address
  (`tailscale ip -4`) by default, never to every interface. Binding to
  `0.0.0.0` / `::` needs an explicit `--any-addr` flag.
- **Real HTTPS.** The certificate is the one `tailscale cert` issues for the
  Mac's MagicDNS name (`<mac>.<tailnet>.ts.net`), so iOS needs no App
  Transport Security exceptions. The app connects to
  `https://<mac>.<tailnet>.ts.net:<port>`, where `<port>` is serve's
  configured port (`port` in `serve.toml`, else the built-in default;
  `beagle serve status` shows it). HTTPS
  certificates must be enabled for the tailnet (admin console → DNS → HTTPS
  Certificates).
- Plain HTTP exists only for local testing: `--no-tls` is refused unless the
  address is loopback (`127.0.0.1`, `::1`).
- `tailscale cert` certificates last 90 days; re-run it and restart
  `beagle serve` to renew.
- **One request per connection, bounded.** At most 32 connections are open
  at once, and each must finish within 30 seconds (no read or write may
  wait more than 15), so idle, half-open or trickling clients free their
  slot on their own. A connection the server closes without an answer
  (busy, client left mid-handshake, out of time) is logged with the reason,
  at most one line every 10 seconds. `GET /v1/health` reports how many
  connections are open.

### Configuration

`~/.config/beagle/serve.toml` (`$XDG_CONFIG_HOME/beagle/serve.toml`), mode
`0600`, written by `beagle serve pair`:

```toml
token = "4f0c…64 hex chars…"          # the bearer token (secret)
host = "mac.example-tailnet.ts.net"   # MagicDNS name, from `tailscale status`
# port = <n>                           # default: built in; `beagle serve pair --port <n>` sets it
# Optional overrides (defaults shown):
# addr = "100.64.0.1"                  # the address to bind; default: `tailscale ip -4`
# cert = "~/.config/beagle/serve/mac.example-tailnet.ts.net.crt"
# key  = "~/.config/beagle/serve/mac.example-tailnet.ts.net.key"
```

The certificate and key are created with:

```sh
mkdir -p ~/.config/beagle/serve
tailscale cert \
  --cert-file ~/.config/beagle/serve/<host>.crt \
  --key-file  ~/.config/beagle/serve/<host>.key \
  <host>
```

When either file is missing, `beagle serve` exits with that exact command.

## Authentication

Every endpoint except `GET /v1/health` needs:

```http
Authorization: Bearer <token>
```

- The token is 32 random bytes as 64 lowercase hex characters, made by
  `beagle serve pair`. `beagle serve pair --rotate` replaces it, which logs
  out every paired phone.
- The server compares tokens in constant time. A missing or wrong token is
  `401` with `WWW-Authenticate: Bearer`.
- The phone keeps the token in the iOS Keychain.

### Pairing

`beagle serve pair` prints a QR code of:

```text
beagle://pair?url=https%3A%2F%2Fmac.example-tailnet.ts.net%3A<port>&token=4f0c…
```

plus the URL and token as plain text. `url` and `token` are
percent-encoded query values. The first `pair` makes the token and saves
it (with the MagicDNS name) to `serve.toml`; later runs show the same
code. `pair --rotate` makes a new token and restarts the background
service so it takes effect — only when that service reads the
`serve.toml` it changed; with another config (`XDG_CONFIG_HOME`) it
leaves the service alone and says so.

### Running it

```sh
beagle serve                 # foreground, logs to stderr
beagle serve install         # launchd agent com.beagle.serve: starts at login,
                             # restarts if it exits (30 s throttle); re-run to restart
beagle serve status          # running? (also shown by `beagle doctor`)
beagle serve uninstall
```

The agent runs `beagle serve` from your home directory with your `PATH`,
plus any of `BEAGLE_SCOUT_ROOT`, `BEAGLE_RECAP_ROOT`, `BEAGLE_STANDUP_ROOT`,
`BEAGLE_RCA_ROOT`, `BEAGLE_TANDEM_ROOT`, `SCOUT_ROOT`, `RECAP_ROOT`,
`STANDUP_ROOT`, `BEAGLE_CONFIG`, `TANDEM_TUI_DB`, `XDG_CONFIG_HOME` and
`XDG_DATA_HOME` set when you ran
`install`, so it reads the stores your shell's `beagle` commands do.

After an upgrade it moves to the new binary on its own. `beagle update`
restarts the agent, and serve checks every 30 s whether the `beagle` it
was started as still resolves to the same file. When it doesn't (a
`brew upgrade` relinked it, or it was rebuilt), serve exits with 75 and
launchd starts the new one. An old process left running would get no
connections: the macOS firewall allows incoming connections per binary,
and the old one's file is gone. Logs:
`~/.local/state/beagle/serve/serve.{out,err}.log`; the first lines name the
store each tool resolved to.

## Conventions

- Only `GET` (and `HEAD`) exist, except under `/v1/devices/` (`PUT`,
  `DELETE`, `POST`), `POST /v1/server-mode/extend` and `PUT
  /v1/features/{tool}`. Anything else is `405`, with `Allow`.
- A tool turned off (`beagle features off <tool>`, or the app's Settings →
  Features) answers [`404 feature_off`](#what-an-off-tools-routes-answer)
  on every route under its prefix.
- Request bodies (device API, `POST /v1/server-mode/extend` and `PUT
  /v1/features/{tool}`) are JSON (`Content-Type:
  application/json`) with `Content-Length`, at most 16 KiB; chunked bodies
  are refused.
- Responses are `application/json; charset=utf-8`, UTF-8, never chunked;
  every response closes the connection.
- Timestamps are RFC 3339 strings. Missing values are `null`; empty lists
  are `[]`. Every documented key is always present.
- **Markdown is returned raw**; the app renders it.
- **Diagrams** come as `{ "name", "text", "ansi" }`: `text` has ANSI escape
  codes stripped (render it monospaced, unwrapped), `ansi` is the raw file
  with its SGR colour codes for clients that can colour it.
- Path segments are validated by each tool's own id type (scout slugs, RCA
  ids, recap ids, `YYYY-MM-DD` dates, `owner/repo` slugs, agentd run ids).
  An invalid id is `400`, an unknown one `404`.
- Large text is capped: a diff past 2 MiB is cut and `truncated` is `true`;
  log tails return at most `?lines=` lines (default 200, max 2000; agent
  run logs max 500 entries).
- Each request is logged on one line to stderr: time, client address,
  method, path (never the query or headers), status, milliseconds.

### Errors

Every non-2xx response has this body:

```json
{ "error": { "code": "not_found", "message": "no scout project `rate-limit-the-api`" } }
```

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | Malformed request or invalid id |
| 401 | `unauthorized` | Missing or wrong bearer token |
| 404 | `not_found` | Unknown path or item |
| 404 | `feature_off` | A route of a tool that is turned off |
| 405 | `method_not_allowed` | A method the endpoint doesn't take |
| 409 | `too_many_devices` | Registering an 11th phone |
| 409 | `not_extendable` | `POST /v1/server-mode/extend` with nothing to extend; `message` says why |
| 409 | `feature_core`, `feature_needed`, `feature_busy` | `PUT /v1/features/{tool}` refused; `message` says why |
| 413 | `too_large` | Request head or body over 16 KiB |
| 415 | `unsupported_media_type` | A device API, extend or features body that isn't JSON |
| 500 | `internal` | A store failed to read; `message` says which file |
| 502 | `push_failed` | APNs didn't take a test push; `message` says why |
| 503 | `push_not_configured` | A test push while `[push]` isn't set up |

## Server

### `GET /v1/health`

No token. For liveness checks (`curl`, launchd, the app before pairing).

```json
{ "ok": true, "connections": { "active": 1, "max": 32 } }
```

`connections.active` counts this request too. If it sits at `max`, every
other client is being turned away; the server log says why.

### `GET /v1/version`

```json
{ "beagle": "0.3.2", "api": 1, "tools": ["scout", "rca", "recap", "standup", "tandem", "rex", "agent", "sandbox"],
  "machine": { "id": "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f", "host": "Studio" } }
```

`api` changes only on a breaking change to this document. `tools` is what
this server can serve, whether or not each is turned on; what is on is
[`GET /v1/features`](#get-v1features).

`machine` says which Mac this is, so a phone paired with several tells them
apart ([`multi-mac.md`](multi-mac.md)). `id` is a random UUID the server
makes once and keeps in `~/.local/state/beagle/serve/machine-id` (mode
`0600`; not the hardware UUID), so it survives a new address or token.
`host` is the Mac's computer name, else its host name. A server that could
not load its id leaves `machine` out, as does a server older than this
field.

### `GET /v1/server-mode`

Whether `beagle server-mode` is keeping this Mac awake as a server. Read
from server mode's state files (`$XDG_STATE_HOME/beagle/server-mode/`);
nothing is checked or changed by the request.

```json
{
  "on": true,
  "since": "2026-11-25T18:00:00Z",
  "until": "2026-11-25T22:00:00Z",
  "seconds_left": 7140,
  "lid": false,
  "startup": { "file": "run.sh", "running": true },
  "checks": {
    "checked_at": "2026-11-25T18:00:05Z",
    "ok": 4,
    "warnings": ["certificate: 9 days left — renew it, then `beagle serve install`"],
    "failures": []
  }
}
```

- `on`: a session is running. When it is `false`, every other field is
  `null` (`lid` is `false`).
- `until` and `seconds_left` are `null` only for a session started by a
  `beagle` from before every session was timed; every newer session has
  an end, at most 24 hours away. `seconds_left` is counted on the Mac (never negative),
  so the phone needn't trust its own clock.
- `lid`: started with `--lid` (stays awake with the lid closed).
- `startup`: the `--start-up` file's name (never its path) and whether it
  is still running; `null` without one.
- `checks`: the checklist as `on` or `beagle server-mode status` last
  printed it (`checked_at`): how many lines passed, and the text of each
  `⚠` and `✗` line. `null` until one ran.

`500 internal` when the server can't read server mode's state.

Server mode stops `beagle serve` when it ends (`beagle server-mode off`),
so usually nothing answers to say `"on": false`: the app reads a refused
connection or a timeout as off.

### `POST /v1/server-mode/extend`

Gives the server-mode session more time, as `beagle server-mode extend
<hours>` does on the Mac. Bearer token required, like every `/v1` route.

```http
POST /v1/server-mode/extend
Authorization: Bearer <token>
Content-Type: application/json

{"hours": 2}
```

- `hours`: a JSON number (decimals ok, `0.5` is 30 minutes), more than `0`
  and at most `24`. The body must be exactly that object: a string, a
  missing `hours` or any other key is `400`.
- The new end is the later of the current end and now, plus `hours`
  (`until` 17:26 + 2 h → 19:26), and it must be at most 24 hours from
  now, or the call is refused (`409`). The session keeps running: `since`,
  `beagle serve`, the startup file and `--lid` are untouched. Several
  calls add up.
- `200`: server mode afterwards, the same JSON as `GET /v1/server-mode`
  (new `until` and `seconds_left`). The app can show it at once, without a
  second request.

| Status | `code` | When |
|---|---|---|
| 200 | — | Extended; body as `GET /v1/server-mode` |
| 400 | `bad_request` | Not a JSON object, `hours` missing, not a number, ≤ 0 or > 24, or another key |
| 401 | `unauthorized` | Missing or wrong bearer token |
| 404 | `not_found` | This `beagle serve` can't extend server mode (not the `beagle` binary) |
| 405 | `method_not_allowed` | Any method but `POST` (`Allow: POST`) |
| 409 | `not_extendable` | Nothing to extend; `message` says which (below) |
| 415 | `unsupported_media_type` | `Content-Type` isn't `application/json` |
| 500 | `internal` | Starting the new timer or writing state failed; the session is unchanged |

`409` messages, verbatim, so the app can show them as they are:

- `server mode is off — nothing to extend`
- `that would end it in 25h00m, and server mode ends at most 24h from now —
  it ends in 20h00m and can be extended by at most 4h00m more` — the new
  end would be more than 24 hours from now; nothing changes.
- `this session has no end time (started by an older beagle) — run
  'beagle server-mode off', then 'beagle server-mode on' to get a timed
  session` — a session from a `beagle` before every session was timed.
  (`GET /v1/server-mode` shows it with `until: null`, so the app can hide
  the extend control.)
- A `--lid` session started by a `beagle` from before extend existed, or one
  started by the old standalone script: the message says to run `beagle
  server-mode off`, then `on -t <hours>` again on the Mac.

The app shows the push "Server mode · ends in 15 min" 15 minutes before a
timed session ends; tapping it opens `beagle://server-mode/extend`
(`docs/serve-push.md`, "Server mode").
## Features

Which beagle tools are turned on, and turning one on or off. The list is
`~/.config/beagle/features.toml` on the Mac (`$XDG_CONFIG_HOME/beagle/…`),
written only by `beagle features`. The server re-reads it when it changes,
so a switch made on the Mac shows on the next request, without a restart.
Core tools (`serve`, `server-mode`) are always on. These routes always
answer, whatever is off.

### `GET /v1/features`

The same JSON as `beagle features list --json`:

```json
{
  "features": [
    { "id": "agent", "name": "Agent", "on": true, "core": false, "needs": [],
      "uses": ["sandbox"], "needed_by": [], "summary": "Scheduled agent jobs" },
    { "id": "crew", "name": "Crew", "on": true, "core": false, "needs": ["scout"],
      "uses": ["sandbox"], "needed_by": [], "summary": "Agent leads that work scout projects" },
    { "id": "rca", "name": "RCA", "on": false, "core": false, "needs": [],
      "uses": ["agent"], "needed_by": [], "summary": "Root-cause write-ups" },
    { "id": "scout", "name": "Scout", "on": true, "core": false, "needs": [],
      "uses": [], "needed_by": ["crew"], "summary": "Multi-step agent projects" },
    { "id": "server-mode", "name": "Server mode", "on": true, "core": true, "needs": [],
      "uses": [], "needed_by": [], "summary": "Keeps this Mac awake as a server" }
  ],
  "problems": []
}
```

- `features`: every tool the Mac knows, switchable ones first, each group
  alphabetical (`agent`, `crew`, `rca`, `recap`, `rex`, `sandbox`, `scout`,
  `standup`, `tandem`, then `serve`, `server-mode`; some left out above).
  `id` is the route prefix (`/v1/<id>`) and the push `tool`; `name` is
  what the app shows. `crew` has no phone screens (Mac only).
- `needs`: hard needs (it can't be on while they are off); `uses`: soft
  (some parts need them); `needed_by`: the tools that hard-need it.
- `problems`: what is wrong with `features.toml` (unreadable, unknown
  names), as sentences to show. With an unreadable file every tool is on.
- An older `beagle serve` answers `404 not_found`: treat every tool as on.

### `PUT /v1/features/{tool}`

Turns one tool on or off, as `beagle features on|off <tool>` does on the
Mac (the server runs exactly that, `--json`, so the phone and the CLI share
one code path and one lock). Bearer token required.

```http
PUT /v1/features/rca
Authorization: Bearer <token>
Content-Type: application/json

{"on": false, "dry_run": false, "force": false}
```

- `on`: required boolean. `dry_run` (default `false`): only say what would
  happen; nothing changes. `force` (default `false`): turn it off even
  though work is live (`feature_busy`); the live work is left to finish,
  never killed. `force` is ignored when turning on. Any other key is `400`.
- A switch can take a while (each step it runs is capped at 2 minutes; the
  whole call at 10): give the request a long timeout.
- `200`: the `GET` document as it now stands (as it would be, with
  `dry_run`), plus the steps:

```json
{
  "features": [ … ],
  "problems": [],
  "dry_run": true,
  "actions": [
    { "what": "beagle rca agent uninstall (com.beagle.agentd)", "ok": true, "message": "would run (dry run)" },
    { "what": "park ~/.claude/skills/beagle → ~/.local/state/beagle/features/parked/rca/.claude/skills/beagle",
      "ok": true, "message": "would run (dry run)" },
    { "what": "rca off", "ok": true, "message": "rca is off" }
  ]
}
```

- `actions`: notes first, then each background step in order, then one
  `"<tool> on|off"` per tool switched. `what: "note"` is a sentence, not a
  step (a soft dependency's warning, "also turning on scout (crew needs
  it)", what `force` let through): show it as a note.
  A step that failed is `ok: false` and the switch still happened (`200`):
  the gates are what make a tool off, and `beagle features sync` or
  `beagle doctor` retry the step.

| Status | `code` | When |
|---|---|---|
| 200 | — | Switched (or, with `dry_run`, what would happen) |
| 400 | `bad_request` | Not a JSON object, `on` missing or not a boolean, or another key |
| 401 | `unauthorized` | Missing or wrong bearer token |
| 404 | `not_found` | A tool the Mac doesn't know |
| 405 | `method_not_allowed` | Any method but `PUT` (`Allow: PUT`) |
| 409 | `feature_core` | A core tool (`serve`, `server-mode`) |
| 409 | `feature_needed` | Another tool that is on needs it; `message` names it |
| 409 | `feature_busy` | Live work and no `force`; `message` lists it and how to stop it |
| 415 | `unsupported_media_type` | `Content-Type` isn't `application/json` |
| 500 | `internal` | The switch couldn't run, timed out, or failed; `message` says why |

`409` messages are `beagle features`' own words, shown as they are, e.g.
`crew needs scout — turn crew off first: beagle features off crew scout`.
After a `feature_busy`, the app can offer "Turn off anyway" (`force:
true`). Turning on a tool whose need is off turns that on too; `actions`
says so in a note.

### What an off tool's routes answer

Every route under an off tool's prefix (`/v1/rca`, `/v1/rca/…`), after the
token check:

```json
404 { "error": { "code": "feature_off",
      "message": "RCA is turned off on this Mac — turn it on in Settings → Features, or `beagle features on rca`" } }
```

`404`, so an app that doesn't know `feature_off` treats it as "nothing
there". `/v1/health`, `/v1/version`, `/v1/server-mode…`, `/v1/devices/…`
and `/v1/features…` always answer. Pushes from an off tool are dropped and
its notification settings are hidden but kept (`serve-push.md`).

## Scout

Reads the store `beagle scout root` names (`$BEAGLE_SCOUT_ROOT` or `$SCOUT_ROOT`, else the
nearest `.scout-store`, else `root` in `~/.config/beagle/scout.toml`, else
`~/.scout`). The server never runs
scout's auto-pause sweep: a read never changes a task.

### `GET /v1/scout/projects`

Same order and fields as `beagle scout list --json` (open projects first,
then most recently active), plus `goal` and `last_activity`.

```json
{
  "projects": [
    {
      "id": "rate-limit-the-api",
      "title": "Rate-limit the public API",
      "status": "active",
      "goal": "Every public endpoint answers 429 past 100 requests a minute per key.",
      "tasks_closed": 1,
      "tasks_total": 4,
      "working": ["02-add-allowlist"],
      "waiting": [],
      "blocked": [],
      "changed": { "02-add-allowlist": "2026-11-12T10:30:00Z" },
      "links": ["ABC-123"],
      "created": "2026-11-12T09:00:00Z",
      "updated": "2026-11-12T10:30:00Z",
      "last_activity": "2026-11-12T10:42:10Z"
    }
  ],
  "warnings": []
}
```

`status`: `planning` | `active` | `paused` | `done` | `dropped`.
`working` and `waiting`: ids of the tasks in that status (`waiting` means
the agent waits on CI, a review or a merge; nothing is needed from you).
`blocked`: ids of the tasks waiting on you. `changed`: for every working,
waiting or blocked task, when its file last changed (RFC 3339), by id.
`warnings`: files that failed to load (never fatal).

### `GET /v1/scout/projects/{id}`

The project, its `project.md` body, its tasks in order, and the handoff
(the `## Next steps` an agent picking the project up reads first).

```json
{
  "id": "rate-limit-the-api",
  "title": "Rate-limit the public API",
  "status": "active",
  "goal": "Every public endpoint answers 429 past 100 requests a minute per key.",
  "links": ["ABC-123"],
  "created": "2026-11-12T09:00:00Z",
  "updated": "2026-11-12T10:30:00Z",
  "last_activity": "2026-11-12T10:42:10Z",
  "markdown": "## Goal\n\nEvery public endpoint …",
  "tasks": [
    {
      "id": "01-map-request-path",
      "number": 1,
      "slug": "map-request-path",
      "title": "Map the request path",
      "status": "done",
      "checklist": { "done": 3, "total": 3 },
      "links": [],
      "created": "2026-11-12T09:00:00Z",
      "updated": "2026-11-12T09:40:00Z"
    }
  ],
  "handoff": { "task": "01-map-request-path", "markdown": "Next is 02: …" },
  "warnings": []
}
```

`handoff` is `null` when no task has written next steps.

### `GET /v1/scout/projects/{id}/tasks/{task}`

`{task}` is a number (`2`, `02`), a full id (`02-add-allowlist`) or a slug.

```json
{
  "project": "rate-limit-the-api",
  "id": "02-add-allowlist",
  "number": 2,
  "slug": "add-allowlist",
  "title": "Add the allowlist",
  "status": "working",
  "checklist": { "done": 1, "total": 4 },
  "links": ["https://github.com/acme/widgets/pull/42"],
  "created": "2026-11-12T09:00:00Z",
  "updated": "2026-11-12T10:30:00Z",
  "markdown": "## Context\n\n…\n\n## Steps\n\n- [x] …",
  "next_steps": null
}
```

`status`: `todo` | `working` | `paused` | `waiting` | `blocked` | `done` | `skipped`.
`waiting` is silent: it emits no event, so it never sends a push (see "Devices (push notifications)" below).
`markdown` is the whole body (frontmatter removed). Attached agent sessions
are deliberately not served: they hold raw command output.

### `GET /v1/scout/projects/{id}/log?lines=200`

The tail of the project's `log.md`, oldest first.

```json
{
  "project": "rate-limit-the-api",
  "lines": [
    "- 2026-11-12 10:30 [02-add-allowlist] starting: add the allowlist table"
  ],
  "truncated": true
}
```

## RCA

Reads the store `beagle rca` resolves (config `root`, else the nearest
directory holding `rcas/`), active and archived workspaces alike.

### `GET /v1/rca`

`rcas` is exactly what `beagle rca list --json` prints for active and
archived workspaces (sidebar order: active first, open before closed, then
severity, then newest). `broken` lists directories that failed to load.

```json
{
  "rcas": [
    {
      "id": "2026-05-12-example-checkout-timeouts",
      "title": "Checkout requests time out under load",
      "severity": "high",
      "status": "finished",
      "created": "2026-05-12T14:03:00Z",
      "updated": null,
      "systems": ["checkout-api", "postgres"],
      "tags": [],
      "prs": [],
      "published": false,
      "published_at": null,
      "archived": false
    }
  ],
  "broken": [{ "dir": "half-written", "reason": "rca.toml: missing field `title`" }],
  "warnings": []
}
```

`severity`: `critical` | `high` | `medium` | `low` | `info`.
`status`: `investigating` | `fixing` | `review` | `agent` | `final-review` | `finished`.

### `GET /v1/rca/{id}`

The manifest entry, tickets, which sections exist (in tab order) and the
diagram names.

```json
{
  "rca": { "id": "2026-05-12-example-checkout-timeouts", "title": "…", "…": "same keys as /v1/rca" },
  "tickets": ["https://tracker.example.com/ABC-123"],
  "sections": [
    { "name": "summary", "title": "Summary", "present": true },
    { "name": "timeline", "title": "Timeline", "present": true },
    { "name": "root-cause", "title": "Root Cause", "present": true },
    { "name": "impact", "title": "Impact", "present": true },
    { "name": "remediation", "title": "Fix", "present": true },
    { "name": "commands", "title": "Commands", "present": false },
    { "name": "final-review", "title": "Final Review", "present": true },
    { "name": "notes", "title": "Notes", "present": true },
    { "name": "log", "title": "Log", "present": true }
  ],
  "diagrams": ["01-request-path.txt"]
}
```

### `GET /v1/rca/{id}/sections/{name}`

`{name}` is a section's file stem from the list above. `404` when the file
does not exist yet.

```json
{ "id": "2026-05-12-example-checkout-timeouts", "name": "summary", "title": "Summary", "markdown": "Checkout requests …" }
```

### `GET /v1/rca/{id}/diagrams/{n}`

`{n}` is a 1-based index into `diagrams` or the file name.

```json
{ "name": "01-request-path.txt", "text": "client ──▶ api ──▶ db\n", "ansi": "client \u001b[31m──▶\u001b[0m api ──▶ db\n" }
```

## Recap

Reads the store `beagle recap` resolves (`$BEAGLE_RECAP_ROOT` or `$RECAP_ROOT`, else `root` in
`~/.config/beagle/recap.toml`, else the nearest directory holding
`recaps/`).

### `GET /v1/recap?archived=false`

Exactly the rows `beagle recap list --json` prints (drafts, open, merged,
closed). `?archived=true` lists the archive instead.

```json
{
  "recaps": [
    {
      "id": "widgets-42",
      "repo": "acme/widgets",
      "number": 42,
      "title": "ABC-123: retry webhook deliveries",
      "state": "open",
      "ticket": "ABC-123",
      "created": "2026-11-18T15:20:00Z",
      "url": "https://github.com/acme/widgets/pull/42"
    }
  ],
  "warnings": []
}
```

`state`: `draft` | `open` | `merged` | `closed`.

### `GET /v1/recap/{id}`

The manifest, the write-up and its diagrams; the diff and the comments are
separate calls because they can be large.

```json
{
  "id": "widgets-42",
  "archived": false,
  "manifest": {
    "repo": "acme/widgets",
    "number": 42,
    "title": "ABC-123: retry webhook deliveries",
    "url": "https://github.com/acme/widgets/pull/42",
    "state": "open",
    "author": "octocat",
    "branch": "retry-webhooks",
    "base": "main",
    "ticket": "ABC-123",
    "ticket_url": "https://tracker.example.com/ABC-123",
    "additions": 120,
    "deletions": 14,
    "files": 6,
    "created": "2026-11-18T15:20:00Z",
    "updated": "2026-11-19T09:02:00Z",
    "merged_at": null
  },
  "summary": "## TL;DR\n\n…",
  "diagrams": [{ "name": "01-retry-loop", "text": "…", "ansi": "…" }],
  "warnings": []
}
```

### `GET /v1/recap/{id}/diff`

```json
{ "id": "widgets-42", "diff": "diff --git a/src/hooks.rs b/src/hooks.rs\n…", "truncated": false }
```

### `GET /v1/recap/{id}/comments`

The threads the Comments tab shows (as last synced; the server never calls
GitHub), each with whether you have read it and the agent's review.

```json
{
  "id": "widgets-42",
  "fetched": "2026-11-19T09:05:00Z",
  "threads": [
    {
      "id": "t-901",
      "kind": "inline",
      "path": "src/hooks.rs",
      "line": 88,
      "resolved": false,
      "outdated": false,
      "state": null,
      "place": "src/hooks.rs:88",
      "read": false,
      "comments": [
        {
          "id": "901",
          "author": "octocat",
          "bot": false,
          "context": false,
          "created": "2026-11-19T08:50:00Z",
          "body": "Should this back off?",
          "url": "https://github.com/acme/widgets/pull/42#discussion_r901"
        }
      ],
      "review": { "in_short": "Yes: …", "markdown": "…", "current": true }
    }
  ]
}
```

`kind`: `inline` | `conversation` | `review` (`state` is the review state,
e.g. `APPROVED`, for `review`). `review` is `null` when no agent review
exists; `current` is `false` when people replied after it was written.

## Standup

Reads the store `beagle standup` resolves (`$BEAGLE_STANDUP_ROOT` or `$STANDUP_ROOT`, else `root` in
`~/.config/beagle/standup.toml`, else the nearest directory holding
`standups/`).

### `GET /v1/standup`

Exactly the rows `beagle standup list --json` prints, newest first.

```json
{
  "reports": [
    { "date": "2026-11-20", "title": "Webhook retries land", "since": "2026-11-19", "tickets": 3 }
  ]
}
```

### `GET /v1/standup/{date}`

`{date}` is `YYYY-MM-DD` or `latest`.

```json
{
  "date": "2026-11-20",
  "weekday": "Friday",
  "title": "Webhook retries land",
  "since": "2026-11-19",
  "created": "2026-11-20T11:00:00-05:00",
  "overview": "## Big picture\n\n…",
  "diagrams": [{ "name": "01-flow", "text": "…", "ansi": "…" }],
  "tickets": [
    {
      "id": "ABC-123",
      "title": "Retry webhook deliveries",
      "url": "https://tracker.example.com/ABC-123",
      "state": "In Review",
      "state_kind": "review",
      "systems": ["webhooks"],
      "prs": ["https://github.com/acme/widgets/pull/42"],
      "summary": "## What happened\n\n…",
      "diagrams": []
    }
  ],
  "warnings": []
}
```

Tickets come most active first, as in the TUI. `state_kind`: `progress` |
`review` | `blocked` | `done` | `todo` | `other`.

## Tandem

Reads the review TUI's store (`beagle tandem paths` → `review_tui.store`).
Posting comments and approving stay on the Mac.

### `GET /v1/tandem/queue`

The rows `beagle tandem list` prints, in the same order (ready first, newest
request first within a stage).

```json
{
  "prs": [
    {
      "repo": "acme/widgets",
      "number": 42,
      "title": "ABC-123: retry webhook deliveries",
      "stage": "ready",
      "verdict": "mergeable-with-suggestions",
      "open_comments": 2,
      "requested_at": "2026-11-19T08:00:00Z",
      "started_at": "2026-11-19T08:01:00Z",
      "approved": false,
      "error": null
    }
  ]
}
```

`stage`: `ready` | `reviewing` | `queued` | `failed` | `done` | `merged` |
`closed`. `verdict`: `mergeable` | `mergeable-with-suggestions` |
`mergeable-with-unknowns` | `not-mergeable` | `null`. An LGTM review
(`mergeable`, no comment above `info`) is `done` as soon as it loads. An
absent store is an empty queue.

### `GET /v1/tandem/prs/{owner}/{repo}/{number}`

The agent's summary and its local review comments (roots first, replies
nested), as the TUI's Summary and Comments tabs show them.

```json
{
  "repo": "acme/widgets",
  "number": 42,
  "title": "ABC-123: retry webhook deliveries",
  "url": "https://github.com/acme/widgets/pull/42",
  "state": "open",
  "author": "octocat",
  "verdict": "mergeable-with-suggestions",
  "summary": {
    "markdown": "**Mergeable with suggestions** — …",
    "agent": "claude",
    "head_sha": "4be1c0d",
    "updated_at": "2026-11-19T08:20:00Z"
  },
  "comments": [
    {
      "id": "6f1e…",
      "path": "src/hooks.rs",
      "line": 88,
      "end_line": null,
      "severity": "issue",
      "status": "open",
      "posted": false,
      "author": "claude",
      "tag": "correctness",
      "body": "This retries without a cap …",
      "suggestion": null,
      "created_at": "2026-11-19T08:19:00Z",
      "replies": []
    }
  ]
}
```

`summary` is `null` before a review has run. `title`, `url`, `state` and
`author` are `null` until the PR's details have been fetched. `severity`:
`info` | `suggestion` | `issue` | `blocker`. `status`: `open` | `accepted` |
`rejected` | `resolved` | `archived`. Replies have the same keys (their own
`replies` is always `[]`). A PR with no store yet is `404`.

## Rex

The events a Rex hook wrote with `beagle events emit --tool rex`, read
from `~/.local/state/beagle/events/rex.jsonl` and its rotated
`rex.jsonl.1` ([`serve-push.md`](serve-push.md#rex)).

### `GET /v1/rex/events?session=<id>`

```json
{ "events": [ { "id": "0b6c1a52-…", "time": "2026-12-08T10:00:00Z", "kind": "blocked",
    "session": "session:01a251ad-…", "session_name": "api", "tab": "tests",
    "title": "Rex · api", "subtitle": "■ Needs you: tests", "body": "Allow edit to src/lib.rs?" } ] }
```

Newest first, at most 50. `session` (optional, percent-encoded or not)
keeps only that session's events, exact match. `tab` is `""` when the
event named none. No spool yet is an empty list, not an error.

### `GET /v1/rex/sessions`

Each session's current state, for sessions that are done or need you:

```json
{ "sessions": [ { "session": "session:01a251ad-…", "session_name": "api", "tab": "tests",
    "state": "blocked", "time": "2026-12-08T10:00:00Z", "title": "Rex · api",
    "subtitle": "■ Needs you: tests", "body": "Allow edit to src/lib.rs?" } ] }
```

- A session's state is its newest `done`, `blocked` or `working` event
  (`notification` is ignored). Only sessions whose state is `done` or
  `blocked` are listed: one that went back to work (`working`) drops off.
- Newest first. A session whose state is more than 24 hours old is left
  out (likely closed or forgotten).
- Every field is a string, never `null` (`""` when absent); `state` is
  `done` or `blocked`; the text fields are that event's.
- No spool yet is an empty list.

## Agent

Reads agentd's state dir (`beagle agent`: `$AGENTD_STATE_DIR`, else
`$XDG_STATE_HOME/agentd`, else `~/.local/state/agentd`): `state.db` opened
read-only per request (never created, migrated or written), the
`agentd.heartbeat` file, and the write-ups runs leave on disk. Investigation
write-ups come from the `investigations_dir` in agentd's `ui.yaml`, read once
at startup. Starting, killing and resuming runs stay on the Mac.

**Workflows.** A *job* is an entry agent (scheduled, declared
`entrypoint`, or one that has started a chain) plus the *steps* it fans out
to. The job's shape is a DAG: the edges its manifests declare (`triggers:`)
unioned with every agent-to-agent edge its runs have shown. A *run* of a
job is a tree of step runs: each step run's `parent_run_id` is the run that
triggered it. `GET /v1/agent` gives each job's shape; `GET
/v1/agent/runs/{id}` gives the run tree (the *chain*) a run belongs to.
These are the same shapes agenttop draws.

Every run, wherever it appears, has these keys (the **run** object):

```json
{
  "id": "implement-20261208190703-a1b2a1b2",
  "project": "acme",
  "agent": "implement",
  "state": "failed",
  "trigger": "manual",
  "parent_run_id": "context-20261208190650-c3d4c3d4",
  "model": "sonnet",
  "cost_usd": 0.42,
  "num_turns": 31,
  "exit_code": 1,
  "created_at": "2026-12-08T19:07:03Z",
  "started_at": "2026-12-08T19:07:05Z",
  "finished_at": "2026-12-08T19:12:40Z",
  "duration_seconds": 335
}
```

`state`: `pending` | `running` | `succeeded` | `failed` | `timedout` |
`killed` (`pending` and `running` are live). `trigger`: `cron` | `manual`
(a step started by another run is `manual`, with `parent_run_id` set).
`parent_run_id` is `null` for a chain's first run, and may name a run that
retention has since deleted. `model` is the run's override, `null` for the
agent's default. `cost_usd` and `num_turns` are what the runner reported,
`null` until it does (and always for script runs). `duration_seconds` is
`null` until the run finishes; for a live run, count from `started_at`
(else `created_at`). Run params, environment, paths and token usage are not
in the run object.

### `GET /v1/agent`

The daemon, every job with its shape, and every agent.

```json
{
  "daemon": {
    "state": "running",
    "running": true,
    "last_heartbeat": "2026-12-08T19:20:00Z",
    "heartbeat_age_seconds": 3,
    "tick_seconds": 5,
    "message": null
  },
  "jobs": [
    {
      "key": "acme/ticket",
      "project": "acme",
      "entry": "ticket",
      "schedule": null,
      "enabled": true,
      "running": true,
      "active_steps": ["implement"],
      "active_run_ids": ["implement-20261208190703-a1b2a1b2"],
      "last_run": { "id": "ticket-20261208190640-e5f6e5f6", "…": "a run object" },
      "steps": ["ticket", "context", "implement", "investigate", "report"],
      "edges": [
        { "from": "ticket", "to": "context" },
        { "from": "context", "to": "implement" },
        { "from": "context", "to": "investigate" },
        { "from": "implement", "to": "report" },
        { "from": "investigate", "to": "report" }
      ],
      "tree": [
        { "agent": "ticket", "depth": 0 },
        { "agent": "context", "depth": 1 },
        { "agent": "implement", "depth": 2 },
        { "agent": "report", "depth": 3 },
        { "agent": "investigate", "depth": 2 },
        { "agent": "report", "depth": 3 }
      ]
    }
  ],
  "agents": [
    {
      "project": "acme",
      "name": "implement",
      "runner": "claude",
      "model": "sonnet",
      "schedule": null,
      "timezone": "utc",
      "enabled": true,
      "entrypoint": false,
      "triggers": ["report"],
      "timeout_minutes": 30,
      "max_concurrent": null,
      "running": 1,
      "pending": 0,
      "last_run": { "id": "implement-20261208190703-a1b2a1b2", "…": "a run object" }
    }
  ]
}
```

- `daemon.state`: `running` (ticking) | `stalled` (process alive, no tick
  for three ticks or a minute) | `stopped` (no process, or no heartbeat
  file: nothing is scheduled and queued runs won't start). `running` is
  `state == "running"`. `last_heartbeat`, `heartbeat_age_seconds` and
  `tick_seconds` are `null` with no heartbeat file. `message` is agenttop's
  banner (`"agentd STOPPED (last seen 2h ago) — nothing scheduled, nothing
  starts"`), `null` while running. Show it whenever it isn't `null`.
- `jobs`: newest activity first. `running` is whether any run anywhere in
  the job is live; `active_steps` names the steps those runs are on (a set,
  sorted: two runs of one job can be at different steps), and
  `active_run_ids` the live runs. `last_run` is the newest run of the entry
  agent (`null` if it has never run).
- A job's shape: `steps` is every agent in it once, entry first, in
  depth-first order; `edges` is every `from → to` once. Draw the DAG from
  these two. `tree` is the same graph as agenttop prints it, depth-first
  from the entry, siblings by name: a step reachable two ways appears under
  each parent. Cycles are cut (a step is not repeated below itself) and the
  depth stops at 12. A job that has never run and declares no `triggers` is
  just its entry.
- `agents`: every agent agentd has loaded, steps included, by project then
  name. `entrypoint` is whether it is a job's entry. `triggers` are the
  steps its manifest says it starts. `running` / `pending` count its live
  runs. Prompts, commands, environment and paths are not served.
- No state dir or no `state.db` yet: `jobs` and `agents` are `[]` (and the
  daemon is reported from its heartbeat as usual).

### `GET /v1/agent/runs?project=&agent=&state=&limit=50`

```json
{ "runs": [ { "id": "implement-20261208190703-a1b2a1b2", "…": "a run object" } ] }
```

Newest first. Every filter is optional: `project` and `agent` are names
(letters, digits, `-`, `_`, `.`), `state` one run state, `limit` a number
clamped to 1..=500 (default 50). Anything else is `400`. No store yet is
`{ "runs": [] }`.

### `GET /v1/agent/runs/{id}`

One run, the chain it belongs to, and what it wrote.

```json
{
  "run": {
    "id": "implement-20261208190703-a1b2a1b2",
    "…": "the run object's keys, plus:",
    "live": false,
    "params": { "ticket": "ABC-123" },
    "workdir": "/Users/me/src/widgets"
  },
  "headline": "Tests failed in the retry path",
  "writeup": {
    "kind": "step",
    "markdown": "# Implement\n\n…",
    "truncated": false
  },
  "children": [ { "id": "report-20261208191300-0f9e0f9e", "…": "a run object" } ],
  "chain": {
    "root_run_id": "ticket-20261208190640-e5f6e5f6",
    "cost_usd": { "total": 1.37, "partial": false },
    "runs": [
      { "id": "ticket-20261208190640-e5f6e5f6", "…": "a run object", "depth": 0 },
      { "id": "context-20261208190650-c3d4c3d4", "…": "a run object", "depth": 1 },
      { "id": "implement-20261208190703-a1b2a1b2", "…": "a run object", "depth": 2 },
      { "id": "report-20261208191300-0f9e0f9e", "…": "a run object", "depth": 3 }
    ]
  },
  "events": [
    { "ts": "2026-12-08T19:12:39Z", "tag": "error", "source": "test", "body": "3 failed" }
  ]
}
```

- `run`: the run object plus `live` (pending or running), `params` (the
  `-p key=value` params it was started with, as agenttop's run pane shows
  them; `{}` for none) and `workdir` (`null` until it starts).
- `headline`: the one line the run wrote for its notification
  (`data/<id>/notify.txt`), `null` if none or pruned.
- `writeup`: the write-up agenttop's `w` opens for this step, raw Markdown,
  most specific first: `kind` `investigation` (`<investigations_dir>/<id>/OUTPUT.md`),
  `step` (the step's own `data/<id>/summary.md`), `run`
  (`summaries/<id>.md`), then `chain` (the chain root's
  `summaries/<root>.md`). `null` when there is none; most steps write none,
  and retention sweeps them (data dir with the logs, summaries after a day).
  Cut at 256 KiB, with `truncated` `true`.
- `children`: the runs this one triggered directly, oldest first.
- `chain`: the whole run tree this run is in, walked up `parent_run_id` to
  the oldest run still stored (`root_run_id`) and then down to every run
  below it, depth-first, children oldest first; `depth` 0 is the root. At
  most 200 runs. `cost_usd.total` sums every reported cost in the tree;
  `partial` is `true` when some run has not reported one yet (live, or a
  runner that reports no price), so the total is a floor.
- `events`: the last 20 entries of the run's feed, as in the log below.
- Unknown run: `404`; an id with characters other than letters, digits,
  `-`, `_`, `.`: `400`.

### `GET /v1/agent/runs/{id}/log?lines=200`

The end of the run's feed, as agenttop's log view shows it: the runner's
stream-json turned into readable entries (thinking, tool calls, results, the
final answer), or a script's lines with their level and source.

```json
{
  "run_id": "implement-20261208190703-a1b2a1b2",
  "state": "failed",
  "live": false,
  "pruned": false,
  "truncated": true,
  "entries": [
    { "ts": "2026-12-08T19:12:38Z", "tag": "tool", "source": null, "body": "Bash: cargo test" },
    { "ts": "2026-12-08T19:12:39Z", "tag": "error", "source": "test", "body": "3 failed" }
  ]
}
```

- `lines` is how many entries, clamped to 1..=500 (default 200); not a
  number is `400`. `truncated` is `true` when older entries were left out.
- `tag` is the entry's kind: for model runs `init`, `thinking`, `text`,
  `tool`, `tool_result`, `result`, `denied`, `hook`; for script runs the
  level `debug` | `info` | `step` | `ok` | `warn` | `error` | `out`, with
  `source` the script's `source:` prefix (`null` otherwise); `state` and
  `note` are the daemon's own entries, `clipped` an entry too large to
  store. Treat unknown tags as plain text. `body` is sanitised, may span
  lines, and is capped at 1,200 characters.
- `pruned` is `true` when the run's log file is gone: retention deletes it
  (and most of the feed) 4 hours after the run ends. A pruned run is still
  listed; its feed keeps only the evidence of how it ended (`state`, `note`,
  `result` and `ERROR` lines) for a week, then nothing, so `entries` may be
  short or `[]`. A live run is never pruned.
- Poll a live run (`live: true`) for more; there is no streaming.

## Sandbox

Reads `beagle sandbox`'s run folders (`~/.local/state/beagle/sandbox/<id>/`:
`run.toml`, `state.json`, the runner's `status.json`, `plan.md`,
`checkpoint.md`, `out/stack.json`, `logs/runner.log` and
`logs/proxy-access.log`) through `sandbox::view`, the same reads the
sandbox TUI makes. Stopping and resuming stay on the Mac. Nothing comes
from the Keychain, a run's env or its credentials; `last_event` and
`detail` are scrubbed the way the run's pushes are (anything shaped like a
token becomes `[redacted]`).

### `GET /v1/sandbox`

Every run, newest start first.

```json
{
  "runs": [
    {
      "id": "fix-retry-3f9a",
      "title": "Fix the retry loop",
      "status": "blocked",
      "live": false,
      "attempt": 2,
      "round": 4,
      "max_rounds": 10,
      "cost_usd": 2.1,
      "max_usd": 5.0,
      "started": "2026-12-10T11:00:00Z",
      "updated": "2026-12-10T11:59:00Z",
      "runtime_secs": 3540,
      "last_event": "stopped: blocked_auth, exit 10",
      "stop_reason": "blocked_auth",
      "detail": "Claude's token was rejected (401)",
      "link": "beagle://sandbox/fix-retry-3f9a"
    }
  ]
}
```

- `status`: `starting` | `running` | `stopping` | `blocked`
  (`blocked_auth`, `agent_blocked`, `critical_command`) | `done` |
  `stopped` (a limit: `budget`, `timeout`, `no_progress`) | `killed` |
  `failed` | `orphaned` (not ended, its runner is gone). `live` is `true`
  for the first three.
- `round`/`max_rounds`, `cost_usd`/`max_usd` and `runtime_secs` count
  across every attempt; `attempt` goes up by one on each resume.
- `started`/`updated` are this attempt's, `null` when unknown;
  `stop_reason` and `detail` are `null` until it stops.
- No run folders yet is an empty list.

### `GET /v1/sandbox/{id}`

The list's fields, plus:

```json
{
  "checkpoint": "+++\nprs = [101]\n+++\n\n## Done\n- ...",
  "prs": [
    { "name": "01-retry-policy", "title": "the policy", "number": 101,
      "url": "https://github.com/acme/widgets/pull/101" },
    { "name": "02-client-retries", "title": "the client", "number": null, "url": null }
  ],
  "prs_planned": false,
  "scout_project": "sandbox-fix-retry-3f9a",
  "scout_task": null,
  "traffic": [
    { "time": "2026-12-10T11:02:00Z", "method": "CONNECT", "host": "example.com",
      "port": "443", "status": "403", "sent": 0, "received": 3870, "allowed": false }
  ]
}
```

- `checkpoint`: `checkpoint.md` as markdown (with its `+++` frontmatter),
  `null` before the first stop.
- `prs`: the stack in order, from `out/stack.json` while the run is live,
  else `state.json`'s `stack`, else the checkpoint's `prs`, else the
  plan's `## PRs` lines with `prs_planned: true`. `title` is the plan
  line's scope; `number`/`url` are `null` until the PR is opened.
- `scout_project`: the scout project the runner mirrors progress into
  (`/v1/scout/projects/{scout_project}`): its own `sandbox-<id>`, or the
  lead's project the run reports into.
- `scout_task`: the lead's task (`NN-slug`) the run logs into
  (`/v1/scout/projects/{scout_project}/tasks/{scout_task}`); `null` for a
  run with its own project.
- `traffic`: the last 50 proxy rows, oldest first. `allowed` is `false`
  for a refusal; `port`/`status` are `-` when squid logged none.
- An id other than lowercase letters, digits, `-` and `_`: `400`. Unknown
  run: `404`.

## Devices (push notifications)

The phone registers for push and keeps its notification settings here.
The full design (event spool, APNs, the app side) is
[`serve-push.md`](serve-push.md). `{device}` is a UUID the app makes once.

| Method + path | Answer |
|---|---|
| `PUT /v1/devices/{device}` | `201` the first time, else `200`, with the settings document |
| `DELETE /v1/devices/{device}` | `204`, also when it was already gone |
| `GET /v1/devices/{device}/notifications` | `200`, the settings document |
| `PUT /v1/devices/{device}/notifications` | `200`, the settings document as saved |
| `POST /v1/devices/{device}/test` | Sends a test push now: `200 {"delivered": true, "message"}`, `502 push_failed` with APNs' reason, or `503 push_not_configured` without `[push]` |

`PUT /v1/devices/{device}` takes:

```json
{ "apns_token": "a1b2…64-200 hex…", "environment": "development",
  "topic": "dev.beagletools.beagle", "name": "iPhone", "mac_label": "Studio" }
```

- `environment` is `development` (Xcode installs) or `production`.
- `topic` is the app's bundle ID.
- `name` is 1–64 printable characters.
- `mac_label` (optional) is what the phone calls this Mac, 1–64 printable
  characters. Its pushes carry it as `beagle.machine.label`; without it
  they carry the Mac's `host`. A registration without it clears it. Send
  it only to a server whose `/v1/version` has `machine`: an older one
  answers `400` to the unknown field.
- Unknown fields are `400`; at most 10 phones (`409`).

The settings document:

```json
{
  "settings": { "scout": { "enabled": true, "events": { "blocked": true, "project_done": true,
                "project_started": true, "task_done": false, "task_paused": true, "task_started": false } } },
  "catalog": [ { "tool": "scout", "name": "Scout", "events": [
    { "kind": "blocked", "label": "A task is blocked (needs you)", "default": true, "sound": true } ] } ]
}
```

(`catalog` lists every kind; one shown.) `catalog` leaves out tools that are
[turned off](#features), so the app doesn't offer them; `settings` keeps
every tool, off ones included. `PUT …/notifications` takes the
`settings` object alone. A missing tool or kind gets its default, except a
tool that is off: it keeps what was saved, so turning it back on brings
back the phone's choices. An unknown tool or kind, or a non-boolean, is
`400`. A new phone starts with each tool's own
defaults (scout's: `blocked`, `project_started`, `project_done` and
`task_paused` on).

Phones live in `~/.local/state/beagle/serve/devices.json` (mode `0600`).
`beagle serve pair --rotate` forgets them all.
