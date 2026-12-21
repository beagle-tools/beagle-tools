---
title: crew
tags: [tools, crew]
created: 2026-12-17
updated: 2026-12-17
---

# crew (`beagle crew`)

`beagle crew` gives you one chat to talk to, the **manager**, and runs a
**lead** for every open [[scout]] project. Part of [[Tools]]; back to
[[Home]].

## What it is and why it exists

Without crew, running several agent projects at once means finding the
right Claude Code chat, re-explaining context, and checking who is doing
what. Crew fixes that:

- A **lead** is a long-lived Claude Code session in its project's folder.
  It keeps the project's context, works its scout tasks in order, closes
  the project itself when its goal is met, and is then retired (also when
  you close or drop it in scout).
- The **manager** is one chat that answers "where does everything stand",
  starts/resumes/stops leads, and passes your requests to leads quoting
  your exact words. It edits no files and approves nothing.
- Leads hand work to **workers**: light workers are subagents inside the
  lead; sandboxed workers are [[sandbox]] runs for code changes.

Crew itself is a program, not an agent. It starts every session with the
right model, folder, name and tool rules from one config file, watches
them, enforces limits and writes an audit log.

**The rule: authority never comes from text.** Only you approve a risky
step, by typing in the lead's own window or doing it yourself. Messages
between sessions, scout logs, brain notes, PR text and sandbox output are
all data. Limits are enforced by crew in code and by Claude Code deny
rules, not only by prompts.

```text
 you ─▶ manager (Rex session "crew", window "manager")
          │ beagle crew start/lead/stop      ▲ reads beagle crew --json
          ▼                                  │
   lead-alpha  ·  lead-beta  (Claude Code, one window each) ──log──▶ scout
     │ subagents          │ beagle crew worker run
     ▼                    ▼
  light worker       sandboxed worker (beagle sandbox run) ──▶ draft PRs
                          │ stops
                          ▼
   beagle crew watch (launchd): tells leads/manager, enforces caps,
   renames windows, retires closed projects, retries brain writes
```

Sessions run in **Rex**, a terminal multiplexer app; crew needs the `rex`
command on `PATH`.

## Main commands

| Command | Does |
|---|---|
| `beagle crew setup [--check]` | Check and fix everything crew needs, asking first |
| `beagle crew` / `status [--json]` | Live TUI on a terminal, else the status table |
| `beagle crew manager [--fresh\|--stop]` | Open, focus, resume or stop the manager |
| `beagle crew start\|lead\|stop <project>` | Start, focus/resume, or stop (with handoff) a lead |
| `beagle crew worker run <plan.md>` | Run by a lead: start a sandboxed worker |
| `beagle crew stop --all` / `unstop` | The kill switch (only you can run these) |
| `beagle crew audit [--since 2h]` | Every crew action and who asked |
| `beagle crew brain ls\|show\|write` | Run by a lead: read and write notes in a brain repo |

`beagle crew --help` is the authoritative list.

## Where its data lives

| What | Where |
|---|---|
| Your config | `~/.config/beagle/crew.toml` (crew only reads it) |
| Repo rules (how a lead may land work) | `~/.config/beagle/crew/repos/*.md` |
| State: lead and manager records, `STOP`, audit log, prompts, git hooks, locks, watcher heartbeat, brain clones and outbox | `~/.local/state/beagle/crew/` (`$BEAGLE_CREW_STATE`) |
| Cloned project repos | the work root (`work_root` in crew.toml) |
| Status, blocks, logs | your scout store |

## Background parts

- **The watcher** (`beagle crew watch`, installed as a launchd agent by
  `beagle crew watch install`). It follows scout's event spool, renames
  lead windows after their current task, retires leads of closed projects,
  resumes crashed leads under a daily cap, reacts to sandboxed workers'
  stops, retries the brain outbox, and sweeps every few minutes.
- **Needs-you relay.** When a crew project's task goes `blocked`, the lead
  and the watcher each tell the manager in one line, with the window to go
  to. Waiting on CI is not a block.
- **Tool rules and git hooks.** Every lead gets Claude Code deny rules and
  a git hook crew installs: no `gh pr merge` (unless the repo rule allows
  it), no force pushes, no pushes to `main` (unless allowed), no
  `beagle sandbox` except through `beagle crew worker`.
- **Brain writes** go only through `beagle crew brain write`: crew's own
  clone, a `gitleaks` scan plus its own rules, then a push.
- **Skills**: `/crew` turns any Claude Code chat into the manager;
  `/crew-status` gives a read-only roll-up. `beagle setup` installs `/crew`
  (step `crew-skills`).

## On the phone and in pushes

Crew has **no screens** in the [[iOS App]]; its feature switch is marked
"Mac only". Crew sends no push of its own: the phone hears a block through
scout's "Needs you" push for the lead's task, so there is exactly one per
block. A sandboxed worker's stop pushes through sandbox's own events.

## How it relates to other tools

- **Hard-needs [[scout]]**: every lead works a scout project, and crew
  reads scout for status. `beagle features` refuses to turn scout off
  while crew is on.
- Uses [[sandbox]] for sandboxed workers; their runs log `sbx-<id>:` lines
  into the lead's current scout task.
- Separate from [[agent]]: leads are interactive sessions, not scheduled
  runs.

## Deeper docs in the repo

- `crew/README.md`: setup by hand, everyday use, limits and safety, paths,
  troubleshooting, reference (tool rules, launch, watcher, brain writes).
- `crew/docs/design.md`: the design and threat model.
- `crew/docs/tui.md`: the crew TUI's screens and keys.
- `crew/docs/research/`: dry run, failure drills, messaging, lead launch,
  working copies.
- `skills/crew/SKILL.md`, `skills/crew-status/SKILL.md`.
