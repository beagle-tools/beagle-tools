---
title: scout
tags: [tools, scout]
created: 2026-12-17
updated: 2026-12-17
---

# scout (`beagle scout`)

`beagle scout` lets you watch what your agents are working on, and why.
Part of [[Tools]]; back to [[Home]].

## What it is and why it exists

On long, multi-step work, agent and human both lose the thread: the agent
forgets where it was, and you can't tell what it is doing. Scout gives the
work a shape:

- a **project**: one goal, explained so someone new to the stack can follow;
- an ordered list of small, precise **tasks** that get there.

The agent keeps that picture current through the CLI (taught by the
`/scout` and `/scout-build` skills). You keep `beagle scout` open in a pane
and see, live, which task it is on, what it just did, and how far along the
goal is. Everything is plain Markdown on disk, in a folder you can keep in
git.

A typical loop:

```text
/scout <goal>  ─▶ agent researches, writes project + tasks ─▶ you review in beagle scout
                                                                    │
/scout-build <project> (fresh session) ◀────────────────────────────┘
   └─ per task: start ─▶ log narration ─▶ tick steps ─▶ verify ─▶ outcome ─▶ done
      stops to ask before anything outward-facing (push, PR, deploy)
```

## Task statuses

| Status | Means |
|---|---|
| `todo` | not started |
| `working` | an agent is on it now |
| `paused` | started, nobody on it (by hand, or auto-paused after a quiet spell) |
| `waiting` | agent's part done for now; waiting on CI, a review or a merge. Silent |
| `blocked` | needs you. Notifies |
| `done` / `skipped` | finished / replanned away |

Projects use `planning`, `active`, `paused`, `done`, `dropped`. A project
done for a day is archived from the TUI's list (nothing on disk changes).

## Main commands

| Command | Does |
|---|---|
| `beagle scout` | The TUI: projects, then a task's Task · Outcome · Session · Project · Log tabs |
| `beagle scout list [--json]` / `show <project>` | Every project / "where were we?" |
| `beagle scout new`, `task add\|start\|wait\|block\|done`, `log` | What agents run (via the skills) |
| `beagle scout watch [--auto]` | Stream the shell commands a Claude Code session runs, live |
| `beagle scout session show <project> <task>` | The slice of the Claude session that worked a task |
| `beagle scout skill install`, `hook install`, `init`, `notify test` | Setup |

`beagle scout help` is the authoritative list.

## Where its data lives

A **store** is a folder of projects. `beagle scout root` prints which one is
in use: `--root`, `$BEAGLE_SCOUT_ROOT`, the nearest folder with a
`.scout-store` file, `root` in `~/.config/beagle/scout.toml`, else
`~/.scout`.

```text
<store>/<project>/
  project.md         Goal · The problem · How this part of the stack works · The plan · Done when
  log.md             timestamped activity
  tasks/NN-<slug>.md Context · Objective · Why · Steps · Done when · Outcome
  sessions/          per-task session slices (git-ignored)
<store>/.sessions/   raw hook recordings for `watch` (git-ignored, pruned)
```

Files are Markdown with TOML frontmatter; unknown fields are rejected so
typos surface. Session recordings hold raw command output, which may
include secrets, so `init` keeps them out of git. Events go to
`~/.local/state/beagle/events/scout.jsonl`.

## Background parts

- **Claude Code hooks** (`beagle scout hook install`, added to
  `~/.claude/settings.json` with a one-time backup). Around every Bash
  command they run `beagle scout hook`, which appends a JSON line to the
  session recording and always exits 0, so it can't slow or break Claude.
  The same hooks run the extract–transform–load that fills each task's
  Session tab from Claude's transcript.
- **Auto-pause**: a `working` task quiet for `pause_after` (from
  `scout.toml`) becomes `paused`, a sign the agent stalled. Checked by the
  TUI and by `list`/`show`.
- **macOS notifications** through a small `Scout.app` built from
  `terminal-notifier` (by `beagle scout notify setup`), so banners carry
  scout's dog icon. Clicking one focuses the agent's pane.
- **Skills** `/scout` and `/scout-build`, compiled into the binary from
  `scout/tui/skills/` so they always match the CLI.

No daemon. `beagle setup` runs the three one-time steps (skills, hooks,
store).

## On the phone and in pushes

The [[iOS App]]'s **Scout** screen lists projects, then a project's tasks,
plan and log, then a task's body and outcome (`/v1/scout…` in
[[serve-api]]).

Every scout notification event is also written to the event spool,
whatever the Mac's banner settings say: `blocked`, `project_started`,
`project_done`, `task_done`, `task_started`, `task_paused`. `waiting` is
never written. [[beagle serve]] follows the spool and pushes to the phone,
which has its own per-kind switches. Scout was the first tool to push, and
its record is the template every other tool's follows. Contract:
[[serve-push]] ("The event spool"); overview: [[Push Notifications]].

## How it relates to other tools

- **[[crew]] hard-needs scout**: every lead works a scout project; a
  blocked crew task reaches you as scout's "Needs you" push.
- **[[sandbox]]** mirrors each run into the store as `sandbox-<id>`, or logs
  into a lead's task.
- Uses the shared TUI toolkit in `utils/` ([[Shared Utils]]).

## Deeper docs in the repo

- `scout/README.md`: quick start and troubleshooting.
- `scout/tui/README.md`: the full guide (skills, TUI and keys, `watch`,
  session logs, notifications and `scout.toml`, store and file format).
- `scout/tui/AGENTS.md`: module layout and rules for contributors.
- `scout/tui/skills/scout/SKILL.md`, `scout/tui/skills/scout-build/SKILL.md`.
