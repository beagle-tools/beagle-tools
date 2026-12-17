---
title: Agent Onboarding
tags: [guides, onboarding, agents]
created: 2026-12-17
updated: 2026-12-17
---

# Agent Onboarding

This note is for an AI coding agent (or a person) arriving in beagle-tools
with no context. beagle-tools is a public monorepo of developer tools that
help you run and watch coding agents: a live task board ([[scout]]),
root-cause analyses ([[rca]]), PR review ([[tandem]], [[recap]]), scheduled
agents ([[agent]]), a locked container for agents ([[sandbox]]), and more.
Almost all of them ship inside **one Rust binary, `beagle`** ([[The beagle Binary]]). Desktop apps and the [[iOS App]] install separately.

Part of [[Guides]]. Back to [[Home]].

## Minutes 0–5: read the entry points

| Order | File | Why |
|---|---|---|
| 1 | `AGENTS.md` (root) | The repo map, the rules that apply everywhere, the verify commands. `CLAUDE.md` only includes it. |
| 2 | The `AGENTS.md` (or `README.md`) of the tool you'll change | App-specific architecture and invariants. The root `AGENTS.md` table says which guide each tool uses. |
| 3 | `docs/CODING_STANDARDS.md` | The one set of rules. See [[Coding Standards Overview]]. |
| 4 | `docs/TESTING.md` | What tests your change needs. See [[Testing Overview]]. |
| 5 | `docs/SDLC.md` | How a change gets from idea to release. See [[Pull Request Flow]]. |

If an app guide seems to contradict the standards, **the standards win**.
Flag the conflict; don't pick a side quietly.

## Minutes 5–10: know where things live

Every tool is one top-level folder named like its `beagle` subcommand
(`scout/`, `rca/`, `crew/`, …). Inside it, each runnable part has its own
folder and libraries go in `lib/`:

```text
 <tool>/
   tui/       the `beagle <tool>` command (a crate linked into beagle)
   daemon/    a background process, if any
   desktop/   a Tauri desktop app, if any
   web/       a static site, if any
   lib/<x>/   libraries
   docs/ examples/ deploy/ skills/ ...
```

`make standards` fails any other layout (`scripts/ci/layout.mjs`). Detail:
[[LAYOUT]] and [[Workspace and Crates]].

The shared places:

| Path | What |
|---|---|
| `beagle/` | The `beagle` command itself, plus `serve/` ([[beagle serve]]) |
| `utils/` | Rust helpers shared by two or more tools, and the Swift package BeagleKit ([[Shared Utils]]) |
| `ios/` | The Beagle iPhone app for every tool ([[iOS App]]) |
| `standards/` | Shared lint, format and compiler config |
| `scripts/` | CI, release, dev and GitHub helper scripts |
| `skills/` | Agent skills, some embedded into `beagle` |
| `packaging/` | Homebrew formulas and casks ([[Homebrew Tap]]) |
| `docs/` | This vault and the long-form docs |

There is **one cargo workspace at the root** with one `Cargo.lock`. Only the
Tauri desktop shells keep their own workspace. Frontends use **pnpm only**,
through corepack.

## Minutes 10–15: the rules you must not break

**Never:**

- Commit or push from the main checkout. Work in a worktree on a branch
  from `origin/main`. See [[Working in a Worktree]].
- Put any employer, client, private org or repo name, internal host,
  ticket key or work email anywhere: code, tests, fixtures, docs or commit
  metadata. The repo is public. Use neutral examples like `acme/widgets`
  and `ABC-123`. `scripts/check-affiliation.sh` enforces this.
- Commit with a personal email. Use a GitHub noreply address
  (`scripts/check-commit-email.sh`).
- Put a secret, token or credential in code, logs, caches or fixtures.
- Weaken a check, raise the 400-line limit, add an `#[allow]` without a
  reason, or turn off a lint to get green. Fix the code or split the file.
- Copy or override shared config (`rustfmt.toml`, `standards/*`, the
  toolchain) inside an app.
- Create a `package-lock.json`.
- Let a test touch the network, sleep, use a TTY, run a real agent, or
  read your real home directory.
- Merge with admin rights unless the maintainer told you to. See
  [[Pull Request Flow]].

**Always:**

- Run `make standards` plus the gate for the app you touched
  (`make check-<app>` or `make check-rust`) before you say you're done.
  They run exactly what CI runs.
- Ship tests with new logic, and a regression test with every bug fix.
- Put a `release:*` label on any PR that changes an app.
- Update the tool's `AGENTS.md` (and the docs) when you change an on-disk
  or IPC format.

## Tooling quirks worth knowing

- The `Makefile` puts cargo and node on `PATH` itself, because an agent's
  fresh shell often has neither. Prefer `make …` targets over bare `cargo`
  when your shell can't find the tools.
- A docs-only change (Markdown in `docs/`, a tool's `docs/`, or a
  `README.md` / `AGENTS.md`) skips every app gate in CI. Markdown that a
  binary embeds (`skills/`, some `tui/docs/`) still counts as code. See
  [[Change Detection]].
- `make bootstrap-check` reports what's missing on a machine without
  changing anything ([[GETTING_STARTED]]).

## Where to go next

- The tool you'll touch: [[Tools]].
- How the pieces fit: [[Architecture]].
- Words you don't know: [[Glossary]].
