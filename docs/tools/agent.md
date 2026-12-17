---
title: agent
tags: [tools, agent]
created: 2026-12-17
updated: 2026-12-17
---

# agent (`beagle agent`, agentd)

`beagle agent` runs your own coding agents on your own Mac, on a schedule
or on demand. Part of [[Tools]]; back to [[Home]].

## What it is and why it exists

You describe an agent in a small YAML **manifest**: a prompt, which CLI
runs it (`claude`, `codex`, a plain `script`, or `sandbox`), where it works
and when. A daemon, **agentd**, loads the manifests, starts runs on a cron
schedule or when you ask, runs each one in its own tmux session, and keeps
every run in one local SQLite store.

The problem it solves: recurring agent work ("every weekday, triage new
issues", "recap my PRs") without a hosted service, with every run
inspectable (attach to its tmux session, read its log, kill it) and with
guard rails on by default (runs can't push to `main`, skip hooks, merge or
approve PRs unless a manifest allows it).

It borrows Kubernetes' shape:

| Kubernetes | agentd | Meaning |
|---|---|---|
| Namespace | project (a folder of manifests) | A group of related agents |
| Workload | agent (one YAML file) | Prompt + runner + schedule |
| Pod | run | One execution of an agent |
| Container | tmux session `agentd-<run id>` | The process doing the work |

A **job** is an agent nothing else starts; it must ship a
`jobs/<job>/job-purpose.md` saying what it is for and how it fails, or it
doesn't load. Jobs can be **chains**: a cheap script step looks at the
world and fans out to model steps, handing files over through a shared
data directory (`$AGENTD_DATA_DIR`).

## Main commands

| Command | Does |
|---|---|
| `beagle agent` (or `top`) | The live dashboard: jobs → runs → logs |
| `beagle agent -j <job> -p k=v` | Run a job now; prints the run id first |
| `beagle agent apply` / `get jobs\|runs\|…` | Load manifests and list what exists |
| `beagle agent logs <id> -f`, `attach`, `kill`, `resume` | Follow, enter, stop, or re-run a failed step in its chain |
| `beagle agent errors [--json]` | What broke in the last 48 hours, deduplicated |
| `beagle agent examples list\|install <name>` | Ready-made projects built into the binary |
| `beagle agent daemon install\|restart\|uninstall` | The launchd service |

`beagle agent --help` is the authoritative list. Inside a run, start other
runs with `$AGENTD_CTL run <project>/<agent> --parent "$AGENTD_RUN_ID"`.

## Shipped examples

Installed with `beagle agent examples install <name>` (sources under
`agent/examples/`):

- **demo**: a free script job, a fan-out to Claude and Codex, and a tandem
  `review-queue` reviewer.
- **baseline**: upkeep with no model (a watchdog for failing jobs, a daemon
  version check, a nightly `beagle doctor`, worktree and branch cleanup).
- **recap**: writes recaps of your PRs for [[recap]].
- **pr-review**: reviews one PR into [[tandem]]'s queue with a verdict
  (LGTM, mergeable with comments, unmergeable). Nothing is posted to GitHub.
- **sandboxed**: a `runner: sandbox` step that runs as a [[sandbox]] plan.

Example jobs carry `feature: <tool>` so that `beagle features off <tool>`
stops scheduling them.

## Where its data lives

| What | Default |
|---|---|
| Manifests | `~/.config/agentd/manifests/<project>/` (`$AGENTD_MANIFESTS_DIR`) |
| Config (`ui.yaml`, `agentd.yaml`) | `~/.config/agentd/` (`$AGENTD_CONFIG_DIR`) |
| State: `state.db`, `logs/`, `data/<run id>/`, `worktrees/`, heartbeat, guards | `~/.local/state/agentd/` (`$AGENTD_STATE_DIR`) |
| Daemon logs | `~/Library/Logs/agentd/` |
| Push events | `~/.local/state/beagle/events/agent.jsonl` |

The daemon, CLI, dashboard and Agentdesk all read the same `state.db`;
only the daemon changes a run's state. Logs are pruned after hours; run
rows, `ERROR` lines and data dirs stay about a week, which is what makes
`resume` work. Exact retention and caps: `agent/docs/configuration.md`.

## Background parts

```text
manifests ──▶ agentd (launchd, tick every few seconds)
                 │ schedule / queue
                 ▼
          tmux session per run ──▶ claude | codex | script | beagle sandbox
                 │
                 ▼
          state.db ◀── CLI, dashboard, Agentdesk, beagle serve (read)
                 │
                 └─▶ macOS banner + events/agent.jsonl on failure
```

- **agentd**, the scheduler daemon: `beagle agent daemon run`, installed
  as a launchd agent by `beagle agent daemon install`. macOS-first (it
  keeps the Mac awake with `caffeinate`). It restarts itself when the
  installed binary changes. See [[Background Services]].
- **Agentdesk**, a Tauri macOS app over the same store (`agent/desktop/`),
  shipped as a Homebrew cask.
- **Guards**: a `git` shim plus a `pre-push` hook (no pushes to
  `main`/`master`, no `--no-verify`) and a `gh` shim (no merges, approvals
  or write API calls), written to the state dir when the daemon starts and
  put first on every run's `PATH`. A manifest opts out of the GitHub guard
  only with `allow_github_writes: true` (`agent/docs/configuration.md`,
  "Safety rails").
- **Skill**: `/beagle-review-pr` (shipped with rca's skills) runs the
  `pr-review` job for a PR.

## On the phone and in pushes

The [[iOS App]]'s **Agent** screen draws each project's jobs as workflow
trees, then runs grouped by chain, each run's step tree, write-up, events
and log (`/v1/agent…` in [[serve-api]]). A banner shows when the daemon is
down.

Push: one kind, `run_failed`, when a run ends failed or timed out (once per
run, even after a daemon restart). The body is the run's own `notify.txt`
or a fixed line, never logs or params. Tapping opens the run. Contract:
[[serve-push]], section "agentd".

## How it relates to other tools

- Runs the jobs that feed [[recap]] and [[tandem]].
- `runner: sandbox` steps run as [[sandbox]] runs.
- [[crew]] and [[rca]] have their own daemons and don't use agentd.
- `beagle doctor` warns when the daemon's version differs from the CLI's.

## Deeper docs in the repo

- `agent/README.md`: install, first job, troubleshooting table.
- `agent/docs/manifests.md`: every manifest field, params, what a run
  sees, building a chain, sandbox steps.
- `agent/docs/configuration.md`: paths, daemon flags, limits, retention,
  safety rails.
- `agent/AGENTS.md`: architecture and invariants for contributors.
- `agent/desktop/README.md`: Agentdesk.
