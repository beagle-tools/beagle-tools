---
title: Push Notifications
tags: [architecture, serve, push, ios]
created: 2026-12-17
updated: 2026-12-17
---

# Push Notifications

When an agent needs you (a scout task is blocked, an agent run fails, a
server-mode session is about to end), the Beagle [[iOS App]] gets a real
notification, even with the app closed. The Mac sends it straight to
Apple's Push Notification service (APNs) with the user's own key: no relay
and no third-party server. Part of [[Architecture]]; back to [[Home]].

The full design and every event kind are in [[serve-push]]. This note
explains the shape.

## The flow

```text
 tool (scout, agentd, rca agent, tandem, standup, recap, sandbox, server-mode)
   │  status changes
   ├─▶ macOS banner (same text)
   └─▶ append one JSON line ─▶ ~/.local/state/beagle/events/<tool>.jsonl   (the spool)
                                        │
 Rex hook ─▶ beagle events emit ────────┘
                                        ▼
 beagle serve  push thread (polls every few seconds)
   follower: read new whole lines since the cursor
   route: for each registered phone, do its settings allow (tool, kind)?
   sender: ES256 JWT + HTTP/2 ──▶ APNs ──▶ iPhone banner; tap opens beagle://<tool>/…
                                        ▲
 Beagle app ── PUT /v1/devices/{id} ────┘ registers its APNs token and settings
```

## 1. The event spool

Each tool that notifies appends one JSON line per event to its own file in
the shared events directory under beagle's state dir (see [[State on Disk]]). The record format and the append live in
`utils/src/events.rs`, so every writer agrees on them.

- **The tool renders the text once.** Title, subtitle and body are the
  same as the macOS banner. serve needs no per-tool wording rules.
- **Every event is written**, whatever the Mac's own banner settings say.
  The phone has its own settings.
- **Append-only and never fatal.** One small `O_APPEND` write per event,
  so concurrent writers don't interleave. Errors are ignored, like a banner
  that fails to show.
- **Bounded.** Past a size limit the file is rotated to `<tool>.jsonl.1`.
- **Why a file, not a socket or the tool's store:** a CLI can write it with
  no daemon running, serve can follow it without linking every command, and
  events are machine-local noise that shouldn't land in a store the user
  may push to git.

Tools with no crate in this repo (Rex today) write through
`beagle events emit`, which checks the tool and kind against the push
catalog so nothing lands in a spool no phone could ever get.

## 2. Following the spools

A background thread in `beagle serve` polls the spools and keeps a cursor
on disk (file identity + byte offset) in serve's state directory.

- It reads only whole lines and skips unparseable ones with a log line.
- On rotation it finishes the renamed file first.
- On first start, or if the cursor is lost, it starts at the end: old
  events are never replayed.
- After downtime it delivers missed events only up to a short age limit
  (see `beagle/serve/src/push/follow.rs`), so a Mac that slept overnight
  doesn't send a burst of stale news.

## 3. Phones and their settings

The phone registers itself through the device routes of [[beagle serve]]
(`PUT /v1/devices/{device}`). `{device}` is a random install id the app
makes once. serve stores phones and their settings in `devices.json`
(mode `0600`, written atomically) in its state directory.

Settings are per tool and per event kind:

```text
settings = { "<tool>": { "enabled": bool, "events": { "<kind>": bool } } }
```

- **The catalog** of tools and kinds comes from each tool's own crate (for
  example scout's events module, `agent_core::push`, rca's
  `beagle_agent::push`). serve assembles it in
  `beagle/serve/src/push/settings.rs`. Each kind has a default and a sound
  flag.
- A new phone gets every tool's defaults. Missing tools or kinds are filled
  with defaults; unknown ones are dropped.
- Tools turned off in [[Feature Switches]] are hidden from the catalog.

| Tool | Kinds come from | Example kinds |
|---|---|---|
| scout | `scout/tui` events | task blocked, project started/done |
| agent | `agent/lib/core` push | a run failed or finished |
| rca | `rca/lib/agent` push | an RCA agent event |
| tandem, standup, recap, sandbox | each tool's `push` module | per tool |
| rex | serve's `push/rex.rs` (written by `beagle events emit`) | an agent needs you |
| server-mode | serve's `push/server_mode.rs` | ending soon, stopped, not ready |

The exact kinds change with the tools; read them from [[serve-push]] or
the catalog source.

## 4. Sending through APNs

- **Key.** A token-auth `.p8` key from the user's Apple developer account.
  serve looks for it in this order: the `BEAGLE_APNS_*` environment, the
  macOS Keychain ([[Keychain Storage]]), then `[push]` in `serve.toml`
  (a key file copied with mode `0600`). A key from the environment or
  Keychain stays in memory only.
- **Starts held.** serving starts with push "held" (it only logs). The key
  loads on its own thread without a Keychain dialog, then the real sender
  is swapped in. A key that needs approval leaves push off with a log line
  instead of hanging on a dialog nobody can see.
- **Auth and transport.** An ES256 JWT signed with the key, reused for
  most of an hour; HTTP/2 to Apple's production or development host. The
  sender drops dead device tokens.
- **Payload.** Title, subtitle and body from the record, a thread id per
  `<tool>-<project>`, a `beagle://` link, and a machine id and label so a
  phone paired with several Macs knows which one is talking
  ([[multi-mac]]).
- **No key configured** means serve logs the notifications it would have
  sent.

## Server mode as a push source

[[server-mode]] has no long-running process of its own, so serve checks it
on a timer and writes an "ending soon" record to the server-mode spool
when a timed session nears its end. A small state file makes sure it fires
once per session end, even across restarts. The phone can then call
`POST /v1/server-mode/extend`. `beagle server-mode` itself writes the
"stopped" and "not ready" kinds.

## Related

- [[serve-push]]: the full design, per-tool sections, Apple setup.
- [[beagle serve]]: the server that hosts the push thread.
- [[Secrets and Signing]]: how secrets are handled in CI.
