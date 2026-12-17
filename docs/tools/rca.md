---
title: rca
tags: [tools, rca]
created: 2026-12-17
updated: 2026-12-17
---

# rca (`beagle rca`, Beagle RCA)

`beagle rca` is a root-cause-analysis workspace for AI-assisted debugging.
Part of [[Tools]]; back to [[Home]].

## What it is and why it exists

When something breaks, a coding agent (Claude Code, Codex) digs through
logs, metrics and code. rca gives that work a fixed shape: the agent writes
an **RCA workspace**, a folder of Markdown files and ASCII diagrams, and you
watch it appear live in a TUI or the Beagle desktop app. Every RCA has the
same tabs (Summary, Timeline, Root Cause, Impact, Fix, Final Review,
Diagrams, Notes, Log), so you and the next agent know where to look.

It goes past diagnosis: attach the fix PRs, let merges move the RCA along,
and check the agent's own predictions (the Final Review checklist) before
signing it off. `beagle rca similar` ranks past incidents on the same
systems, so the store doubles as memory. Optionally, a daemon writes the fix
PR for you.

The rca desktop app is called "Beagle", and the [[iOS App]] reuses its icon.

## Lifecycle

```text
investigating ─▶ fixing ─▶ review ─▶ agent ─▶ final-review ─▶ finished
   digging      root cause  write-up  daemon     PR open or     verified,
                found       ready     writes     merged:        signed off
                                      the fix    verify it
```

- `agent` is optional; it hands the RCA to the fix daemon.
- While the TUI is open, a background `gh` poll watches attached PRs; when
  all have merged, an RCA at `review` or `agent` moves to `final-review`
  on its own (or `finished` with the `skip-final-review` tag).
- `V` in the TUI (or `beagle rca status <id> finished`) signs it off.

## Main commands

| Command | Does |
|---|---|
| `beagle rca` | The TUI (`?` lists keys; `m` the agents screen) |
| `beagle rca init` | Pick a store here; writes `.beagle`, `toolbox.md`, `systems/` |
| `beagle rca new <id> --title … --severity … --system …` | Scaffold a workspace (agents do this) |
| `beagle rca status <id> <status>`, `log <id> "…"` | Move it along, narrate |
| `beagle rca pr add` / `ticket add` | Attach a fix PR or an issue |
| `beagle rca similar <id>`, `context <id>`, `list --json` | History, one RCA as context, machine-readable list |
| `beagle rca export` / `publish` | One Markdown file; include it in the postmortem site |
| `beagle rca agent install\|status` | The fix daemon's service |

Full list with flags: `rca/docs/reference.md` and `beagle rca --help`.

## Where its data lives

A store is plain files; the on-disk format is a public API read by the TUI,
desktop app, web site, daemon and skills.

```text
<root>/
  toolbox.md           tools the agent may use
  systems/<name>.md    one per service
  rcas/<id>/           rca.toml + summary, timeline, root-cause, impact,
                       remediation, final-review, notes, log, diagrams/
  rcas/archive/<id>/   archived (hidden, still searched)
  exports/<id>.md
```

The store is found from `--root`, `$BEAGLE_RCA_ROOT`, the nearest `.beagle`
file, `root` in `~/.config/beagle/rca.toml`, or the nearest `rcas/` folder
(exact order: `rca/docs/reference.md`, "Finding the store"). The desktop
app ignores `.beagle` files, so it needs `root` in the config.

The fix daemon's own state (SQLite job store, per-session logs, worktrees)
is under `~/.local/state/beagle-agent/`; its control socket is a local unix
socket. Agents are configured in `~/.config/beagle/agents.toml`.

## Background parts

- **The fix daemon**, `beagle rca agentd run` (the binary routes `rca agentd`
  to a separate crate; see `beagle/src/tools.rs`). `beagle rca agent
  install` makes it a launchd agent on macOS or a `systemd --user` unit on
  Linux. It takes RCAs at status `agent`:

  ```text
  RCA at `agent` ─▶ worktree on branch agent/<id> off origin/main
                 ─▶ headless claude implements remediation.md and commits
                 ─▶ daemon pushes, opens the PR, attaches it,
                    moves the RCA to final-review
  ```

  Rust owns every risky step (git, GitHub, RCA status); `claude` only edits
  and commits, and is denied `gh` and `git push`. Failed jobs retry under a
  cap, then are marked failed. It never logs in for you.
- **Skills**: `/beagle` (investigate and write an RCA), `/beagle-review`
  (answer questions about one, read-only) and `/beagle-review-pr` (hands a PR
  to [[agent]]'s `pr-review` job). They are embedded in the binary and
  installed by `beagle rca skill install` or `beagle setup`.
- **Beagle desktop app** (`rca/desktop/`, Tauri) with an Agents view, and a
  **static postmortem site** (`rca/web/`, Astro, Docker image, Helm chart in
  `rca/deploy/`).

## On the phone and in pushes

The [[iOS App]]'s **RCA** screen lists open and finished RCAs (archived on a
toggle) and shows each one's header, tickets, PRs, sections and diagrams,
read-only (`/v1/rca…` in [[serve-api]]).

Pushes come only from the fix daemon: `fix_pr_opened` (the PR URL) and
`gave_up` (after the last attempt fails). Tapping opens that RCA. Contract:
[[serve-push]], section "RCA".

## How it relates to other tools

- Its daemon is separate from [[agent]]'s agentd, though `/beagle-review-pr`
  (installed with rca's skills) drives an agentd job. Turning rca off
  therefore also parks that skill.
- Uses the shared TUI pieces in `utils/` ([[Shared Utils]]).

## Deeper docs in the repo

- `rca/README.md`: install, set up, first RCA, everyday commands,
  troubleshooting.
- `rca/docs/reference.md`: commands, data format, lifecycle, config,
  store lookup, keys, export.
- `rca/docs/agent-runtime.md`: the fix daemon, `agents.toml`, contracts.
- `skills/beagle/SKILL.md`, `skills/beagle-review/SKILL.md`.
- `rca/AGENTS.md`, `rca/desktop/README.md`, `rca/web/README.md`.
