---
title: Guides
tags: [guides, hub]
created: 2026-12-17
updated: 2026-12-17
---

# Guides

This is the hub for **contributor guides**: how to work in the beagle-tools
repo, whether you are a person or an AI coding agent. The other hubs explain
what the tools are ([[Tools]]), how they are built ([[Architecture]]) and how
they ship ([[DevOps]]). These notes explain how to change them safely.

Back to [[Home]].

## Start here

If you just arrived, read these in order:

```text
 [[Agent Onboarding]] ──▶ [[Working in a Worktree]] ──▶ [[Coding Standards Overview]]
                                                               │
       [[Pull Request Flow]] ◀── [[Testing Overview]] ◀────────┘
```

## Notes in this area

| Note | What it covers |
|---|---|
| [[Agent Onboarding]] | The first 15 minutes in this repo: what to read, what never to do, where things live |
| [[Working in a Worktree]] | Why the main checkout is left alone, and how to branch from `origin/main` in a worktree |
| [[Coding Standards Overview]] | The shape of [[CODING_STANDARDS]] and what `make standards` enforces |
| [[Testing Overview]] | Fakes only in unit tests, what runs where, how CI picks tests; a summary of [[TESTING]] |
| [[Pull Request Flow]] | Branch → PR → labels → CI → merge on green → release, plus commit and PR conventions |
| [[Writing Docs in This Vault]] | The conventions every note in `docs/` follows |
| [[Glossary]] | Terms used across the tools, each linked to the note that explains it |

## The long-form docs these guides summarize

The guides are short maps. The detail lives in the repo's existing docs,
which stay where they are:

| Doc | What it holds |
|---|---|
| [[CODING_STANDARDS]] | Every rule, for every language in the repo |
| [[TESTING]] | What tests a change must ship with, and how selection works |
| [[SDLC]] | The issue → PR → merge → release path, and the labels |
| [[LAYOUT]] | The one-folder-per-tool repo layout |
| [[DEVELOPMENT]] | Running apps locally, browser mode, tooling |
| [[GETTING_STARTED]] | Setting up a machine from scratch |
| [[RELEASING]] | Tags, versions, Homebrew, in-app updates |

The root files `AGENTS.md`, `CONTRIBUTING.md` and each tool's own
`AGENTS.md` are the other entry points. [[Agent Onboarding]] says which to
read first.

## Related areas

- [[DevOps]]: [[CI Pipeline]], [[Merge Flow]], [[Release Pipeline]],
  [[Versioning and Release Labels]].
- [[Architecture]]: [[The beagle Binary]], [[Workspace and Crates]],
  [[Shared Utils]].
- [[Tools]]: one note per tool.
