---
title: Home
tags: [home]
created: 2026-12-17
updated: 2026-12-17
---

# Home

**beagle** is a pack of open-source developer tools for working alongside
AI coding agents. They all ship as one command, `beagle`: each tool is a
subcommand (`beagle scout`, `beagle agent`, `beagle crew`, …) built from a
Rust crate in this monorepo. You watch agent work live, read it in plain
language, and decide what reaches the outside world. Everything is
local-first: plain files and SQLite stores on your own machine, plus an
optional read-only HTTPS API (`beagle serve`) for the iPhone app.

This folder, `docs/`, is the map of the repo: what the tools are, how they
are built, how they ship, and how to change them safely.

## Opening the vault

`docs/` is an [Obsidian](https://obsidian.md) vault. Every note is plain
Markdown, so GitHub and any editor read it fine.

1. Install Obsidian.
2. Choose **Open folder as vault** and pick the repo's `docs/` folder.
3. Start from this note. Open the graph view to see how notes link.

No `.obsidian/` settings are committed; Obsidian creates its own on first
open. New notes can start from `docs/_templates/note.md`. The conventions
are in [[Writing Docs in This Vault]].

## The map

```text
                               [[Home]]
                                  │
     ┌────────────────┬───────────┴───────┬──────────────────┐
     ▼                ▼                   ▼                  ▼
 [[Tools]]      [[Architecture]]      [[DevOps]]         [[Guides]]
 what each      how the pieces        how a change       how to work
 command does   fit together          ships to a Mac     in the repo
 agent, crew,   beagle binary,        CI, merge,         onboarding,
 rca, recap,    crates, serve,        release, tap,      worktrees,
 sandbox,       push, services,       install, retry,    standards,
 scout, ...     state, security       signing            tests, PRs
```

## The four areas

- [[Tools]]: one note per `beagle <tool>` command and the iPhone app.
- [[Architecture]]: the one binary, the crates, `beagle serve`, push
  notifications, background services, state on disk and security.
- [[DevOps]]: CI, merging, versioning, the release pipeline, the Homebrew
  tap, installing and updating.
- [[Guides]]: how to contribute, for people and agents: worktrees,
  standards, testing, pull requests, writing these docs.

A few notes worth knowing by name:

- [[Delivery Flow]]: the whole path from branch to a user's Mac in one
  diagram.
- [[Services on Upgrade]]: how the launchd services move onto a new
  binary after an update.
- [[Feature Switches]]: `features.toml`, turning whole tools on and off.
- [[Glossary]]: the terms used across the tools.

## Start here (agents)

Arriving cold to make a change? Read these four in order:

```text
 [[Agent Onboarding]] ──▶ [[Delivery Flow]] ──▶ [[The beagle Binary]] ──▶ [[Pull Request Flow]]
   rules, what never      how a change          how dispatch and         branch, labels,
   to do, where things    reaches users         tools fit together       CI, merge
   live
```

Then open the note for the tool you are changing under [[Tools]].

## The long-form docs

These predate the vault and stay where they are. Vault notes summarize them
and link here for the detail.

| Doc | What it holds |
|---|---|
| [[GETTING_STARTED]] | Setting up a machine from scratch |
| [[POWER_USER]] | Running every tool day to day |
| [[DEVELOPMENT]] | Local setup, `make` targets, running apps |
| [[CODING_STANDARDS]] | Every coding rule, per language |
| [[TESTING]] | What tests a change needs and how CI selects them |
| [[SDLC]] | Issue → PR → merge → release, and the labels |
| [[RELEASING]] | The release contract: tags, versions, assets, secrets |
| [[LAYOUT]] | The one-folder-per-tool repo layout rules |
| [[serve-api]] | The `beagle serve` API contract |
| [[serve-push]] | The push notification design |
| [[multi-mac]] | One iPhone paired with many Macs |
