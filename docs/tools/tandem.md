---
title: tandem
tags: [tools, tandem]
created: 2026-12-17
updated: 2026-12-17
---

# tandem (`beagle tandem` and the Tandem app)

Tandem is local-first code review with an AI agent riding along. Part of
[[Tools]]; back to [[Home]].

## What it is and why it exists

Tandem pulls everything about a GitHub pull request (diff, checks, reviews,
approvers, comments) and lets an agent you already run locally (Claude
Code, Codex, Grok Build, or any command) review the diff with you.

The point: **agent comments never go to GitHub on their own.** They land as
local comments you triage (accept, reject, archive, reply). A comment or an
approval reaches GitHub only when you explicitly post it. Agents do the
legwork; you decide what your teammates see.

It comes in three shapes:

| Shape | What | Store |
|---|---|---|
| **Tandem desktop app** | Differ, threads, live agent feed (Tauri; macOS, Windows, Linux) | the app's `cache.sqlite3` |
| **`beagle tandem`** (the review TUI) | A terminal queue: you queue PRs, a reviewer agent reviews each, you triage in the terminal | `tandem-tui/cache.sqlite3` |
| **`tandem-cli`** / `beagle tandem <cmd>` | JSON out of the app's store, and queuing app reviews | reads the app's store |

The desktop app and the review TUI are independent: you need neither to use
the other, and they keep **separate stores and separate queues**.

## The review TUI's queue

```text
beagle tandem add <PR> ─▶ queued ─claim─▶ reviewing ─ingest─▶ ready ─(you, m)─▶ done
                                              ├─ingest (LGTM)──────────────▶ done
                                              └─fail──▶ failed
```

Something has to do the reviewing: anything that runs `claim`, has an agent
write review JSON lines, then runs `ingest` (or `fail`). The ready-made
reviewers are [[agent]] jobs: `demo/review-queue`, or the `pr-review`
example, which always ends on **LGTM**, **mergeable with comments** or
**unmergeable**. Set `kick` in `~/.config/beagle/tandem.toml` so `add`
starts the reviewer at once. An LGTM review skips `ready` and lands in
`done`.

## Main commands

| Command | Does |
|---|---|
| `beagle tandem` | Open the review TUI (`P` post a comment, `A` approve, `m` done; each asks first) |
| `beagle tandem add <PR>` / `list` | Queue a PR / list the queue |
| `beagle tandem claim` / `ingest` / `fail` | For the reviewer |
| `beagle tandem app-queue` / `app-review --repo … --pr …` | The desktop app's queue (worked only while the app runs) |
| `beagle tandem comments\|paths\|…` | JSON from the app's store |

`beagle tandem --help` (or `tandem/docs/CLI.md`) is the authoritative list.
`beagle tandem update` is not a command; `beagle update` updates it.

## Where its data lives

`tandem-cli paths` prints exact paths. `<data dir>` / `<config dir>` are the
platform's (on macOS both `~/Library/Application Support`).

| What | Where |
|---|---|
| App settings, cache and review data | `<config dir>/tandem/settings.json`, `<data dir>/tandem/cache.sqlite3` |
| App agent runs and checkouts | `<data dir>/tandem/runs/<run>/events.jsonl`, `<data dir>/tandem/worktrees/…` |
| Optional app config (dotfiles) | `~/.config/tandem/tandem.yaml` (`$TANDEM_CONFIG`) |
| Review TUI store | `<data dir>/tandem-tui/cache.sqlite3` (`$BEAGLE_TANDEM_ROOT` or `root`) |
| Review TUI config | `~/.config/beagle/tandem.toml` (`github_user`, `kick`, `root`) |
| Push events | `~/.local/state/beagle/events/tandem.jsonl` |

## Background parts

- No daemon of its own. The desktop app works its own queue every 20 s
  while it runs; the TUI's queue is worked by whatever `kick` or a
  scheduled [[agent]] job starts.
- **Agent runs** are local processes with your user's permissions, but
  without GitHub write access: a dummy `GH_TOKEN`, an empty `gh` config, no
  git credentials, and (for Claude) `--disallowedTools` for `gh`,
  `git push` and `security`. v1 does not fence the network or filesystem;
  a v2 plan moves runs into Docker behind a squid egress proxy
  (`tandem/docs/SANDBOXING.md`).
- **Skill**: `/beagle-review-pr` queues one PR into the `pr-review` job
  (installed with [[rca]]'s skills).

## On the phone and in pushes

The [[iOS App]]'s **Tandem** screen shows the review TUI's queue by stage,
and each PR's verdict, summary and local comments, read-only
(`/v1/tandem…` in [[serve-api]]).

Only the review TUI's queue pushes (the desktop app's reviews don't):
`review_ready`, `review_lgtm` (in place of ready for an LGTM) and
`review_failed`, written by `ingest`, `fail`, or a failed `claim`. The body
is the verdict and comment count, never the comments. Contract:
[[serve-push]], section "Tandem".

## How it relates to other tools

- Its reviewers are [[agent]] jobs (`review-queue`, `pr-review`), tagged
  `feature: tandem`.
- Conceptually close to [[recap]] (both are about one PR) but for
  reviewing others' work, with a verdict, rather than catching up.

## Deeper docs in the repo

- `tandem/README.md`: install, desktop setup, first review, the review TUI,
  safety, scripting, paths, troubleshooting.
- `tandem/docs/CLI.md`: `tandem-cli` and the review TUI (two queues, the
  reviewer contract, config).
- `tandem/docs/ARCHITECTURE.md`: concurrency, cache-first data flow, agent
  review flow, frontend.
- `tandem/docs/SANDBOXING.md`, `tandem/docs/ROADMAP.md`, `tandem/AGENTS.md`.
