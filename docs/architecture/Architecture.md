---
title: Architecture
tags: [architecture, hub]
created: 2026-12-17
updated: 2026-12-17
---

# Architecture

beagle-tools is a monorepo of developer tools that ship as **one command,
`beagle`**. Each tool (scout, rca, agent, crew, sandbox, …) is a Rust
library crate, and the `beagle` binary links them all and dispatches
`beagle <tool> …` to the right one. Around that binary sit a few
long-running services (an HTTPS API for the iPhone app, agent daemons) and
a small set of shared helpers.

This area explains how those pieces fit together and why. For what each
tool *does*, see [[Tools]]. For how code is built and released, see
[[DevOps]]. Back to [[Home]].

## The big picture

```text
                      ┌───────────────────── your Mac ─────────────────────────┐
 terminal ── beagle <tool> ─▶ dispatcher ─▶ tool crate ─▶ tool's store (files)  │
                      │                         │                              │
                      │                         └─▶ events/<tool>.jsonl ─┐     │
                      │                                                  ▼     │
 iPhone ──HTTPS+token─┼──(Tailscale only)──▶ beagle serve ◀── reads stores     │
   ▲                  │                          │  follows spools             │
   └──── push ◀── APNs ◀─────────────────────────┘                             │
                      │  launchd agents: serve, agentd, rca agent, crew watch  │
                      └────────────────────────────────────────────────────────┘
```

## Notes in this area

| Note | What it covers |
|---|---|
| [[The beagle Binary]] | One binary, a subcommand per tool, and how dispatch works |
| [[Workspace and Crates]] | The Cargo workspace, the folder layout rules, and why |
| [[Shared Utils]] | `beagle-utils`: the helpers two or more tools share |
| [[Feature Switches]] | `features.toml`: turning whole tools on and off |
| [[beagle serve]] | The read-only HTTPS API the iPhone app reads |
| [[Push Notifications]] | Event spools → serve → Apple → phone |
| [[server-mode]] | Keeping a Mac awake and ready to serve, for a timed session |
| [[Background Services]] | The launchd agents, and how they survive upgrades |
| [[State on Disk]] | Where config, state, logs and stores live |
| [[Keychain Storage]] | Secrets in the macOS Keychain, written through `/usr/bin/security` |
| [[Tailscale and Networking]] | What listens where, and who can reach it |
| [[Security Model]] | The security rules across every tool |

## Existing reference docs

These older docs stay where they are and hold the detail:

- [[LAYOUT]]: the repo layout rules, enforced by `make standards`.
- [[serve-api]]: the `beagle serve` API contract (every route and shape).
- [[serve-push]]: the push notification design and per-tool event kinds.
- [[multi-mac]]: one iPhone paired with many Macs.
- [[CODING_STANDARDS]], [[DEVELOPMENT]], [[TESTING]], [[RELEASING]].

## Where to start

- New to the code: [[The beagle Binary]], then [[Workspace and Crates]].
- Working on the phone app or the API: [[beagle serve]], then
  [[Push Notifications]].
- Running a Mac as an always-on server: [[server-mode]],
  [[Background Services]], [[Tailscale and Networking]].
- Anything touching secrets or agents: [[Security Model]] and
  [[Keychain Storage]].
