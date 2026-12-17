---
title: Tools
tags: [tools, hub]
created: 2026-12-17
updated: 2026-12-17
---

# Tools

The map of every tool in beagle-tools. Start here if you want to know what
a `beagle <tool>` command is for, where its data lives, and how it ties to
the others. Back to [[Home]].

## What a "tool" is

beagle-tools ships one command, `beagle`. Each tool is a subcommand of it
(`beagle scout`, `beagle agent`, …) and lives in one top-level folder named
exactly like the subcommand (`scout/`, `agent/`, …). The list of tools is
the `TOOLS` table in `beagle/src/tools.rs`; `beagle help` prints it. See
[[The beagle Binary]] for how the binary dispatches, and [[LAYOUT]] for the
folder rules.

Every tool shares the same shape:

- `help` / `--help`, `--version` (beagle's version), `--root DIR` for tools
  with a store, errors prefixed `beagle <tool>:`, exit codes 0 / 1 / 2.
- Plain files or a local SQLite store on your own machine. No hosted
  service.
- A terminal UI when run bare on a terminal, plus CLI commands that agents
  drive (most offer `--json`).
- Can be switched off with `beagle features off <tool>`, which stops its
  background parts and hides it on the phone ([[The beagle Binary]]).

`serve` and `server-mode` are also subcommands, but they are core plumbing
for the phone, not tools you use day to day. They are documented in
Architecture: [[beagle serve]] and [[server-mode]].

## The tools

| Note | Command | One line |
|---|---|---|
| [[agent]] | `beagle agent` | Schedule and run coding agents from YAML manifests (the agentd daemon, a dashboard, Agentdesk) |
| [[crew]] | `beagle crew` | One manager chat and a long-lived Claude Code lead per open scout project, with workers under rules |
| [[rca]] | `beagle rca` | Root-cause-analysis workspaces written by an agent, watched live; a daemon can turn one into a fix PR |
| [[recap]] | `beagle recap` | A PR's diff, a plain-language write-up, and its open review threads side by side |
| [[sandbox]] | `beagle sandbox` | Run one Claude agent on one plan inside a locked Linux container until done |
| [[scout]] | `beagle scout` | Agent work as a project of small, ordered tasks you watch live |
| [[standup]] | `beagle standup` | A catch-up report of what you did since the last standup |
| [[tandem]] | `beagle tandem` | Review PRs with an agent; comments stay local until you post them (plus the Tandem desktop app) |
| [[iOS App]] | (Xcode build) | The Beagle iPhone app: read-only screens for every tool, plus push notifications |

## How they fit together

```text
                     ┌──────────── scout (the shared record of work) ◀────────┐
                     │                    ▲                                    │
  crew ── leads ─────┘                    │ mirror / sbx-<id> log lines        │
    │                                     │                                    │
    └── sandboxed workers ──▶ sandbox ────┘                                    │
                                ▲                                              │
  agent (agentd) ── runner: sandbox ┘                                          │
    │  scheduled jobs:                                                         │
    ├── recap job ──────▶ recap store                                          │
    ├── pr-review job ──▶ tandem review queue                                  │
    └── review-queue job ▶ tandem                                              │
                                                                               │
  rca ── its own daemon (beagle rca agentd) ──▶ fix PR                         │
  standup ── written by any agent on request                                   │
                                                                               │
  every tool ──▶ ~/.local/state/beagle/events/<tool>.jsonl ──▶ beagle serve ──▶ iOS App
                 (push events)                    (also reads each store) ─────┘
```

- **scout** is the hub for "what is the agent doing": crew's leads and
  sandbox runs both report into scout projects.
- **agent** (agentd) is the scheduler: it runs the ready-made jobs that
  fill recap and tandem, and can run sandbox plans as steps.
- **rca** has its own, separate daemon for turning an RCA into a fix PR.
- **beagle serve** reads every tool's store and event spool and serves them
  to the [[iOS App]]. See [[Push Notifications]] and [[serve-push]].

`beagle features` shows these links as "needs" and "used by": crew hard-needs
scout; agent, rca, recap, standup, tandem, sandbox have softer links that
only disable some parts when the other tool is off.

## Background parts at a glance

| Tool | Daemon / service | Skills | Hooks |
|---|---|---|---|
| [[agent]] | agentd under launchd (`beagle agent daemon install`) | `/beagle-review-pr` drives its `pr-review` job | — |
| [[crew]] | the watcher under launchd (`beagle crew watch install`) | `/crew`, `/crew-status` | git hooks it installs for leads |
| [[rca]] | the fix daemon (`beagle rca agent install`, launchd or systemd) | `/beagle`, `/beagle-review`, `/beagle-review-pr` | — |
| [[scout]] | — | `/scout`, `/scout-build` | Claude Code hooks in `~/.claude/settings.json` |
| [[sandbox]] | none of its own; runs in tmux and a podman VM | `/sandbox-plan` | the in-container policy hook |
| [[recap]], [[standup]], [[tandem]] | none; scheduled work goes through agentd jobs | — | — |

`beagle setup` installs the skills, scout's hooks and scout's store; daemons
are always opt-in. See [[Background Services]] and [[State on Disk]].

## Where to read more

- Repo-wide: [[GETTING_STARTED]], [[POWER_USER]], [[DEVELOPMENT]].
- The phone API every tool exposes: [[serve-api]].
- The skills catalogue: `skills/README.md`.
- Contributor guides: [[Guides]], [[Glossary]].
