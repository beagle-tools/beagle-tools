---
title: sandbox
tags: [tools, sandbox]
created: 2026-12-17
updated: 2026-12-17
---

# sandbox (`beagle sandbox`)

`beagle sandbox` hands one Claude agent one plan and lets you walk away.
Part of [[Tools]]; back to [[Home]].

## What it is and why it exists

You write a **plan** (goal, repo, what "done" means, what it may and may
not do, the PRs you want, a budget). `beagle sandbox run plan.md --detach`
starts the agent inside a small, locked Linux container, where it works
round after round until the plan's "Done when" holds. Then a stack of
**draft PRs** waits for review. If it hits something it must not or cannot
do, it stops cleanly, saves a checkpoint, and you resume it later.

Why not run Claude Code on your Mac? There it works **as you**: your shell,
files, `gh` login, cloud credentials and network, guarded only by
permission prompts. In the sandbox every limit is enforced below the agent,
where it can't talk its way past.

```text
 plan.md ─▶ beagle sandbox run ─▶ podman machine (Linux VM)
               │                    pod sbx-<id>: claude -p, round by round,
 Keychain ─────┤ short-lived        user "agent", no root, policy hook
 (Claude, App, │ credentials ─────▶        │
  AWS key)     │                           ▼ only way out
               │                    squid proxy (allowlist, logged) ─▶ internet
 scout ◀───────┤ mirror
 events ◀──────┘ stop, checkpoint, push
```

## The guard rails, in short

| Risk | Hard limit (outside the agent) |
|---|---|
| Touches your Mac | A VM; non-root user; read-only root; nothing of yours mounted |
| Pushes to `main`, merges | Its own GitHub App (or your login) scoped to one repo; rulesets on `main` |
| Changes cloud resources | Its own read-only AWS role with 1-hour keys, only for plans that ask |
| Leaks data, calls odd hosts | No route out but the squid proxy's allowlist |
| Runs forever | Wall-clock, round, spend and no-progress limits in the host-side runner |

An in-container **policy hook** gives fast feedback on top (refuses
`git push` outside its own branches, `gh pr merge`, force pushes, AWS
writes); the first forbidden command ends the run. Threat model:
`sandbox/docs/design.md`. An optional **host-user mode** runs podman as a
separate macOS user so a runtime bug can't reach your home folder.

## Main commands

| Command | Does |
|---|---|
| `beagle sandbox plan new\|check <plan>` | Scaffold a plan; validate it |
| `beagle sandbox run <plan> [--detach]` | Start a run (in tmux with `--detach`) |
| `beagle sandbox` / `ls` | Live TUI / list every run |
| `beagle sandbox logs <id> -f`, `net <id> [allow\|block]` | Runner log; live traffic and allow/block lists |
| `beagle sandbox stop <id>` / `resume <id> [--plan edited.md]` | Stop with checkpoint; next attempt |
| `beagle sandbox image build`, `auth set-…`, `doctor` | One-time setup |

Each run ends with one **stop reason** that is also `run`'s exit code:
`done`, `blocked_auth`, `critical_command`, `budget`, `timeout`,
`no_progress`, `agent_blocked`, `killed`, `failed`. Every stop writes a
checkpoint, pushes uncommitted work to a WIP commit (or a git bundle) and
tears down the containers. `sandbox/README.md` has the full table.

## Where its data lives

- **Run folders**: `~/.local/state/beagle/sandbox/<id>/` (host-user mode:
  `/Users/Shared/beagle-sandbox/runs/<id>/`), holding the plan, state,
  checkpoints, logs and network lists.
- **Credentials**: the macOS Keychain (Claude token, GitHub App or login,
  AWS key), passed to the container only as environment on each exec.
  See [[Keychain Storage]].
- **Images**: in the podman machine, tagged with `beagle`'s version, so
  rebuild after upgrading.
- **Push events**: `~/.local/state/beagle/events/sandbox.jsonl`.

## Background parts

- No daemon. A detached run is a tmux session `beagle-sandbox-<id>` running
  the host-side runner, which drives the podman pod, proxy and network.
- In the image: the policy hook and `sbx-pr`, the tool the agent uses to
  build the stacked draft PRs (`sandbox/lib/policy`, `sandbox/deploy/`).
- **Skill**: `/sandbox-plan` interviews you, writes a plan, runs
  `plan check` until it passes and prints the `run` command (never runs it).
- [[server-mode]] keeps the Mac awake for long runs.

## On the phone and in pushes

The [[iOS App]]'s **Sandbox** screen lists live then ended runs and shows
each run's status, checkpoint, PR stack (opening on GitHub) and recent proxy
traffic; its scout project opens in Scout's screens. Read-only: stopping and
resuming stay on the Mac.

Push kinds: `blocked` (needs you, with the next step), `done` (with the
draft PR count), `failed` (budget, timeout or a crash), and `started` (off
by default). `killed` sends nothing. Summaries are scrubbed of anything
credential-shaped. Contract: [[serve-push]], section "Sandbox".

## How it relates to other tools

- **[[scout]]**: the runner mirrors the agent's project into your scout
  store as `sandbox-<id>`, or logs into an existing task with
  `--scout-project/--scout-task`.
- **[[crew]]**: leads start sandboxed workers through
  `beagle crew worker run`, never `beagle sandbox` directly.
- **[[agent]]**: a manifest with `runner: sandbox` runs one sandbox run per
  agentd run (`agent/docs/manifests.md`, "Sandbox steps").
- Related, but separate: [[tandem]]'s planned v2 agent sandbox.

## Deeper docs in the repo

- `sandbox/README.md`: setup, plans, running, stop reasons, resume, PR
  stack, known limits, troubleshooting.
- `sandbox/docs/design.md`: components, threats, stop reasons, checkpoint
  and run-folder formats, identities, lifecycle.
- `sandbox/docs/reference.md`: a run step by step, the scout mirror,
  credentials, images, the command policy, the network.
- `sandbox/docs/github-setup.md`, `github-user.md`, `aws-setup.md`.
- `sandbox/examples/plan.md`, `skills/sandbox-plan/SKILL.md`.
