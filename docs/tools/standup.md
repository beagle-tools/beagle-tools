---
title: standup
tags: [tools, standup]
created: 2026-12-17
updated: 2026-12-17
---

# standup (`beagle standup`)

`beagle standup` digs up what you did since the last standup, so you don't
have to. Part of [[Tools]]; back to [[Home]].

## What it is and why it exists

Two minutes before standup you want the context back: which tickets moved,
which PRs opened or merged, what you were in the middle of. standup has an
agent gather your tickets, PRs and commits since the last standup and write
them up as plain files. The TUI shows:

- one big-picture **overview**, then
- a short write-up per **ticket**, with ASCII diagrams and one-key links to
  the ticket and its PRs.

It is a catch-up, not a record. standup itself calls no service: the agent
does the gathering with whatever tools it has (usually `gh` for PRs and
commits, and your tracker's CLI or MCP for tickets).

```text
"write today's standup"
   │
   ▼ agent follows `beagle standup guide`
beagle standup last          ─▶ the window (since the newest report)
gather (gh, tracker)         ─▶ what changed
beagle standup new / ticket  ─▶ scaffold report + ticket folders
write overview + write-ups   ─▶ live in the TUI
beagle standup done          ─▶ events/standup.jsonl ─▶ beagle serve ─▶ phone
```

## Main commands

| Command | Does |
|---|---|
| `beagle standup [--date D]` | The TUI on the newest (or a given) report; live-reloads |
| `beagle standup guide` | The agent guide: CLI, on-disk format, workflow |
| `beagle standup new [DATE] [--since DATE]` | Scaffold a report |
| `beagle standup ticket <ID> --title … --url … --state … [--pr URL]` | Add or (with `--update`) rewrite a ticket |
| `beagle standup done [DATE]` | Mark it written; tells the phone |
| `beagle standup list [--json]`, `show`, `last`, `path` | Read reports back |

`beagle standup --help` is the authoritative list.

## Where its data lives

Reports live in `standups/<date>/` under a store root: `--root`, else
`$BEAGLE_STANDUP_ROOT`, else `root` in `~/.config/beagle/standup.toml`, else
the nearest parent with `standups/`, else the current folder. Without
`root` set, a stray `standups/` folder can appear wherever the agent ran;
`beagle standup path` shows which store is in use.

Each report holds a `report.toml` (title, since, created), `overview.md`,
big-picture `diagrams/`, and one folder per ticket with `ticket.toml` (id,
title, url, state, systems, PRs), the write-up `summary.md` and its own
`diagrams/`. The exact format is in the agent guide.

## Background parts

None. No daemon, no hooks, no skill shipped by this repo, and no
`beagle setup` step. Any agent can write a report by following
`beagle standup guide`. If you want one on a schedule, write an [[agent]]
job for it and tag it `feature: standup` so turning standup off pauses it
(no example job ships for standup).

## On the phone and in pushes

The [[iOS App]]'s **Standup** screen opens on the latest report (overview,
diagrams, tickets most active first), with each ticket's write-up, diagrams
and links a tap away, and older reports in a list. Read-only (`/v1/standup…`
in [[serve-api]]).

One push kind, `ready`: written by `beagle standup done`, titled with the
report's date and headline, body the overview's first line. Running `done`
again after a refresh pushes again. Contract: [[serve-push]], section
"Standup".

## How it relates to other tools

- The same pattern as [[recap]]: an agent writes plain files, a TUI renders
  them, a `done` command tells the phone.
- A soft link to [[agent]] (for a scheduled job, if you write one).
- Uses the shared TUI toolkit (`utils/tui`, `beagle-tui`; see
  [[Shared Utils]]).

## Deeper docs in the repo

- `standup/README.md`: quick start, troubleshooting.
- `standup/tui/README.md`: every command, store lookup, keys.
- `standup/tui/docs/AGENT_GUIDE.md`: how an agent writes a report: the
  on-disk format, the overview and per-ticket write-ups, diagrams (also
  `beagle standup guide`).
