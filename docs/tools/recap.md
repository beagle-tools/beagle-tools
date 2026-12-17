---
title: recap
tags: [tools, recap]
created: 2026-12-17
updated: 2026-12-17
---

# recap (`beagle recap`)

`beagle recap` gets you up to speed on a pull request fast. Part of
[[Tools]]; back to [[Home]].

## What it is and why it exists

Point it at a PR and it pulls the metadata and diff from GitHub (through the
`gh` CLI). An agent then writes a plain-language **recap**: the problem one
layer down, why the PR is needed, what the fix does, how to review it, and
what's left. The TUI shows three tabs side by side:

1. **Summary**: the write-up.
2. **Diff**: rendered by your own `delta` if installed, else a built-in
   coloured diff.
3. **Comments**: the PR's open threads from people (bots and ignored
   authors left out), each beside an agent's local review of it.

It is for the moment you need context back: your own PR after a week away,
or someone else's before you review it. **Nothing is ever posted to
GitHub** by recap's agent work. The TUI can, on a confirmed keypress, flip a
PR between draft and ready, merge it (only when approved and green) or close
it.

## Main commands

| Command | Does |
|---|---|
| `beagle recap [ID\|PR]` | The TUI (default: newest PR) |
| `beagle recap new <PR>` / `refresh <ID\|PR>` | Pull a PR; re-pull keeping the write-up |
| `beagle recap done <ID\|PR>` | The write-up is finished: tells the phone |
| `beagle recap list [--json]` / `sync` | List; update PR state |
| `beagle recap comments sync\|pending\|review` | The comment threads and the agent's reviews of them |
| `beagle recap guide` | The agent guide, printed by the binary |

A PR is a URL or `owner/repo#n`; an ID is `<repo>-<n>`. `beagle recap
--help` is the authoritative list.

## Where its data lives

Recaps live in a `recaps/` folder under a store root: `--root`, else
`$BEAGLE_RECAP_ROOT`, else `root` in `~/.config/beagle/recap.toml`, else the
nearest parent with `recaps/`, else the current folder. Set `root` so the
agent, the TUI and the scheduled job all agree (`beagle recap path` shows
which store is in use). The same config file lists comment authors to
ignore. Each recap is a folder `recaps/<repo>-<n>/` with `recap.toml`
(metadata), `diff.patch` (`gh pr diff` output), the write-up `summary.md`,
optional `diagrams/`, and a local-only `comments/` folder of threads and
agent reviews. Agents write `summary.md` and never hand-edit the first two.

## Background parts

Recap has **no daemon**. Two things run on their own:

- **The TUI's poller** checks each PR's state, review decision and CI every
  few minutes while the TUI is open, and syncs comment threads.
- **The recap job** in [[agent]] (`beagle agent examples install recap`):
  a free script gate checks `gh` and the store and finds your open and
  recently merged PRs, then a Claude step writes or refreshes each recap and
  runs `beagle recap done`. Give it a `schedule:` to run on a timer, and
  fill in its "Your context" prompt section so it can read your docs and
  code.

```text
agentd recap job ─▶ beagle recap new/refresh ─▶ Claude writes summary.md
                                                 │
                                    beagle recap done
                                                 ▼
                         events/recap.jsonl ─▶ beagle serve ─▶ phone
```

No skill and no `beagle setup` step: agents follow `beagle recap guide`.

## On the phone and in pushes

The [[iOS App]]'s **Recap** screen lists recaps by state (archived on a
toggle) and shows each one's Summary, Diff and Comments with their agent
reviews, read-only (`/v1/recap…` in [[serve-api]]).

Push kinds (written by whichever command or open TUI notices; recap has no
daemon):

| Kind | When |
|---|---|
| `pr_closed` | A PR's state changes to merged or closed |
| `new_comments` | A comments sync finds new comments from people |
| `ready` | `beagle recap done` marks a write-up finished |

Contract: [[serve-push]], section "Recap".

## How it relates to other tools

- Fed by [[agent]]'s recap job (soft need: with agent off, recap works but
  its scheduled job doesn't run).
- Shares a TUI toolkit (`utils/tui`, `beagle-tui`) with standup, scout and
  the others ([[Shared Utils]]).
- Similar in spirit to [[standup]]: an agent writes plain files, a TUI
  renders them, a `done` command tells the phone.

## Deeper docs in the repo

- `recap/README.md`: quick start, troubleshooting.
- `recap/tui/README.md`: every command, the recap job, phone pushes, store
  lookup, keys.
- `recap/tui/docs/AGENT_GUIDE.md`: how an agent writes a recap and reviews
  comment threads (also `beagle recap guide`).
