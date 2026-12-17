---
title: beagle serve
tags: [architecture, serve, api, ios]
created: 2026-12-17
updated: 2026-12-17
---

# beagle serve

`beagle serve` is a small HTTPS server on the Mac that hands every
beagle tool's data to the Beagle [[iOS App]]. It is read-only JSON, it
listens only on the Mac's Tailscale address, and every request but a health
check needs a bearer token. It also sends push notifications (see
[[Push Notifications]]). Part of [[Architecture]]; back to [[Home]].

The API contract is [[serve-api]]; this note explains the design.

```text
iPhone (Beagle app) ──HTTPS + Bearer token, over Tailscale──▶ beagle serve ──▶ each tool's store
                    ◀──────── push, through Apple (APNs) ────────┘
```

`serve` is a `beagle` subcommand but not a tool: it has no top-level
folder. Its crate is `beagle-serve` at `beagle/serve/`.

## Why it is built this way

| Choice | Why |
|---|---|
| Reads each store through the tool's own crate | The phone sees exactly what the terminal sees; no second parser to drift. |
| Synchronous, one short-lived thread per connection | One user, a handful of requests a minute. Simple beats clever. |
| Tailscale address only, real TLS | Not reachable from the LAN or internet; iOS needs no security exceptions. See [[Tailscale and Networking]]. |
| One random token, no accounts | One user. Rotating it logs out every phone. |

## Request flow

```text
TcpListener (Tailscale IP:port)
  └─▶ server: bounded slot + deadline per connection
        └─▶ tls (rustls, cert from `tailscale cert`)
              └─▶ http: parse request head
                    └─▶ router::handle
                          1. method allowed?           (else 405)
                          2. GET /v1/health?            (answered with no token)
                          3. bearer token valid?        (else 401)
                          4. tool switched off?         (else 404 feature_off)
                          5. route to api::<tool> ─▶ the tool's crate ─▶ its store
```

The order matters: health is the only open route, and everything else is
checked for the token before the path is looked at, so a caller without a
token learns nothing about which paths exist. The token is compared in
constant time.

Connections are bounded: a cap on how many are open at once, and a
deadline for each, so idle or half-open clients can't pile up threads.
The current limits are in `beagle/serve/src/conn.rs` and [[serve-api]].

## Routes

| Group | Methods | Notes |
|---|---|---|
| `/v1/health` | GET | No token. Reports open connections. |
| `/v1/version` | GET | Version, API level, tools, and this Mac's id and name ([[multi-mac]]) |
| `/v1/<tool>/…` for scout, rca, recap, standup, tandem, rex, agent, sandbox | GET | Read-only views of each tool's store |
| `/v1/server-mode` | GET | [[server-mode]]'s state, read from its files |
| `/v1/features` | GET | The [[Feature Switches]] |

**The only write routes:**

| Route | What it writes |
|---|---|
| `PUT`/`DELETE /v1/devices/{device}`, `PUT …/notifications`, `POST …/test` | A phone's push registration and its settings, in serve's own `devices.json` ([[Push Notifications]]) |
| `POST /v1/server-mode/extend` | Moves a timed server-mode session's end later |
| `PUT /v1/features/{tool}` | Turns a tool on or off, by running `beagle features` as a child |

Any other write method is a `405`. Nothing on the phone writes to a tool's
store.

## Pairing

```text
beagle serve pair
  ├─ first run: make a 32-byte random token, ask Tailscale for the MagicDNS name,
  │             save both to serve.toml (mode 0600)
  ├─ print the `tailscale cert` command if the cert is missing
  └─ show a QR code: beagle://pair?url=https://<host>:<port>&token=<token>
phone scans ─▶ probes /v1/health and /v1/version ─▶ saves URL + token (iOS Keychain)
```

`beagle serve pair --rotate` makes a new token, which logs out every
phone, and restarts the service if it reads the same config. `beagle
doctor` warns when the token is old.

## Binding rules

`beagle serve` refuses the two dangerous binds (`check_bind` in
`beagle/serve/src/run.rs`):

- **Every interface** (`0.0.0.0` or `::`) is refused unless `--any-addr`
  is passed.
- **Plain HTTP** (`--no-tls`) is refused anywhere but loopback
  (`127.0.0.1`, `::1`), because it would send the token in clear text. It
  exists for local testing only.

By default the address is the Mac's Tailscale IPv4 (`tailscale ip -4`).

## Stores

At startup serve resolves every tool's store the same way the tool does
with no flags, and logs one line per store. A store that can't be resolved
doesn't stop the server: its routes answer `500` with the reason and the
other tools keep working. The background service copies the store
environment variables from the shell that ran `beagle serve install`, so
re-run `install` after moving a store.

## Running it

| Command | What it does |
|---|---|
| `beagle serve` | Foreground, logs to stderr |
| `beagle serve install` / `uninstall` / `status` | The launchd agent (macOS). See [[Background Services]]. |
| `beagle serve pair [--rotate]` | Token and QR code |
| `beagle serve push setup` / `push test` | The APNs key, and a test push |
| `beagle serve secrets sync` / `status` / `clear` | The APNs key from a secret manager into the Keychain ([[Keychain Storage]]) |

`beagle serve --help` is the authoritative list; the user guide is
`beagle/serve/README.md`.

## Code map

`beagle/serve/src/lib.rs` documents the module layering: `run` → `server`
→ `router` → `api::*`, with `auth`, `stores`, `http`, `tls` below, and
`config`, `tailscale`, `pair`, `service`/`launchd`, `machine`, `push`,
`secrets` and `upgrade` beside them.

## Related

- [[serve-api]]: every route and response shape.
- [[Tailscale and Networking]]: the network side.
- [[Security Model]]: why read-only and tailnet-only.
- [[iOS App]]: the client.
