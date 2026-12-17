---
title: Glossary
tags: [guides, reference, glossary]
created: 2026-12-17
updated: 2026-12-17
---

# Glossary

The words that recur across the beagle tools, in plain terms. Several are
used by more than one tool with slightly different meanings (*run*,
*project*, *store*); the entry says which tool means what. Each term links
to the note that explains it in full.

Part of [[Guides]]. Back to [[Home]].

## The binary and its plumbing

| Term | Meaning | More |
|---|---|---|
| **beagle** | The one Rust binary every terminal tool and daemon ships in. Each tool is a subcommand: `beagle scout`, `beagle rca`, … | [[The beagle Binary]] |
| **tool** | A top-level folder named like its `beagle` subcommand, with one folder per runnable part (`tui/`, `daemon/`, `desktop/`, `web/`, `ios/`) and libraries in `lib/` | [[LAYOUT]], [[Tools]] |
| **store** | Where a tool keeps its data: plain files or SQLite on your disk, never a hosted service. Each tool finds its store root the same way (flag → env var → marker file → config → default). The scout store, the RCA store and Tandem's cache are all stores | [[State on Disk]] |
| **beagle serve** | The small HTTPS server on your Mac that the iPhone app reads from, over your private network, with a bearer token | [[beagle serve]], [[serve-api]] |
| **pairing** | Connecting the iPhone app to a Mac's `beagle serve`: `beagle serve pair` prints a token and QR code the app scans. One phone can pair with several Macs | [[Tailscale and Networking]], [[multi-mac]] |
| **push kind** | The `kind` field of an event a tool appends to its event spool (for scout: `blocked`, `task_done`, `project_started`, …). `beagle serve` matches each kind against the phone's per-tool settings before sending a push | [[Push Notifications]], [[serve-push]] |
| **event spool** | A per-tool JSON-lines file in the state directory that tools append events to and `beagle serve` follows to send pushes | [[Push Notifications]] |
| **server mode** | `beagle server-mode`: one command that gets a Mac ready to serve the phone app (runs your setup steps, starts `beagle serve`, keeps the Mac awake but locked) | [[server-mode]] |
| **feature switch** | `beagle features off <tool>` hides a tool, stops its background parts and drops it from the phone app, without deleting anything | [[The beagle Binary]] |
| **skill** | A Markdown instruction file for a coding agent (`/scout`, `/beagle`, `/crew`, …). Some are embedded in `beagle` and installed by it | [[Tools]] |

## scout

| Term | Meaning | More |
|---|---|---|
| **project** | One goal, plainly explained, broken into ordered tasks. Lives as Markdown in the scout store | [[scout]] |
| **task** | One small step of a project, with a status (todo, working, paused, waiting, blocked, done, skipped) and an outcome | [[scout]] |
| **block** | A task that stops to ask you something. It pings your Mac and phone and waits | [[scout]], [[Push Notifications]] |

## agent (agentd)

| Term | Meaning | More |
|---|---|---|
| **agent / job** | One YAML manifest: a prompt, a runner (Claude, Codex or a command) and an optional schedule | [[agent]] |
| **project** (agent) | A directory of agent manifests: a group of related agents | [[agent]] |
| **run** (agent) | One execution of an agent, in its own tmux session, recorded in SQLite | [[agent]] |
| **agentd** | The daemon that schedules due runs, spawns them, watches them and prunes old logs | [[agent]], [[Background Services]] |

## sandbox

| Term | Meaning | More |
|---|---|---|
| **plan** | The Markdown file you hand `beagle sandbox`: goal, repo, what "done" means, what the agent may and may not do, the PRs you want, a budget | [[sandbox]] |
| **run** (sandbox) | One sandboxed job working a plan inside a locked container, until the plan is done or it stops | [[sandbox]] |
| **round** | One headless agent invocation (`claude -p`) inside a run. The runner checks limits between rounds and stops a run that makes no progress for several rounds | [[sandbox]] |
| **attempt** | One start or resume of a run. A stopped run resumes as the next attempt from its checkpoint | [[sandbox]] |
| **stop reason** | Why a run ended, recorded in its state and checkpoint: for example `budget`, `timeout`, `no_progress`, `blocked_auth`, `critical_command`, `killed` | [[sandbox]] |
| **checkpoint** | The note a stopping run leaves behind (where it was, what's in progress) so a later attempt can resume | [[sandbox]] |

## crew

| Term | Meaning | More |
|---|---|---|
| **manager** | The one chat you talk to. It reports on every lead, passes your requests on, and starts or stops leads. It never does a lead's work | [[crew]] |
| **lead** | A long-lived agent session, one per open scout project, working that project's tasks in order in its own folder | [[crew]] |
| **worker** | A piece of work a lead hands off: a subagent inside the lead (light), or a `beagle sandbox` run (sandboxed) | [[crew]], [[sandbox]] |
| **brain** | A notes vault in a git repo that leads may write lessons into, through crew only | [[crew]] |
| **watcher** | `beagle crew watch`: the background process that tells leads and the manager what changed and enforces limits | [[crew]], [[Background Services]] |

## rca, recap, standup, tandem

| Term | Meaning | More |
|---|---|---|
| **RCA** | Root-cause analysis: a workspace of plain files where an agent writes up what broke, why, and how to fix it. Setting its status to `agent` hands the fix to a daemon that opens a PR | [[rca]] |
| **recap** | A plain-language write-up of one PR (problem, why, the fix, how to review) shown beside its diff and review threads | [[recap]] |
| **standup** | A report of your work since the last standup: one overview, then a short write-up per ticket | [[standup]] |
| **tandem queue** | The terminal review queue in `beagle tandem`: you queue PRs, an agent reviews each (add → claim → ingest or fail), and you triage the results. Agent comments stay local until you post them | [[tandem]] |

## Repo and process

| Term | Meaning | More |
|---|---|---|
| **gate** | The one required CI job. Green means mergeable | [[CI Pipeline]], [[Pull Request Flow]] |
| **`make standards`** | The repo-wide checks: 400-line rule, affiliation guard, commit emails, shared-config drift, CI-script tests | [[Coding Standards Overview]] |
| **affiliation guard** | The check that keeps employer and client names out of the public repo, using patterns kept outside it | [[Coding Standards Overview]] |
| **affected packages** | The cargo packages a PR's diff reaches, plus their dependents. PR CI tests only these | [[Testing Overview]], [[Change Detection]] |
| **docs-only change** | A diff of prose Markdown only. CI skips every app gate and nothing is released | [[Change Detection]] |
| **release label** | `release:patch`, `release:minor` or `release:major` on a PR. It sets the version bump the merge cuts | [[Versioning and Release Labels]] |
| **worktree** | A separate working folder of the same repo on its own branch. All work happens in one | [[Working in a Worktree]] |
| **tap** | The Homebrew tap the tools install from | [[Homebrew Tap]] |
| **vault** | This `docs/` folder: Markdown notes linked into a graph | [[Writing Docs in This Vault]] |

## Related

- [[Agent Onboarding]] — where to start.
- [[Tools]] — one note per tool.
- [[Architecture]] — how the pieces connect.
