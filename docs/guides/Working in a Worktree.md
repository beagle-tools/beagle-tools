---
title: Working in a Worktree
tags: [guides, git, workflow]
created: 2026-12-17
updated: 2026-12-17
---

# Working in a Worktree

A **git worktree** is a second working folder attached to the same
repository. It has its own branch and files but shares the object database,
so creating one is cheap. In beagle-tools, every change is made in a
worktree on a fresh branch from `origin/main`. The main checkout is left
alone.

Part of [[Guides]]. Back to [[Home]].

## Why the main checkout is left alone

The main checkout is usually not idle:

- Someone (a person, or several agents at once) may have work in progress
  there. Switching its branch, stashing or resetting it destroys that work.
- Other tools read it. Locally built binaries, running daemons and dev
  servers (`make dev`) may be built from it.
- Several agents often work in parallel. Each needs its own branch and its
  own files, or they overwrite each other.

So the rule is simple: **don't change the main checkout's branch or files.
Make your own worktree, branch it from `origin/main`, and work there.**

## The shape

```text
 ~/src/beagle-tools            main checkout (left alone)
   └── .git  ◀───────────────── shared object store
 ~/src/wt-my-change            worktree, branch my-change, from origin/main
 <repo>/.claude/worktrees/x    worktree made by an agent tool (ignored by git)
```

The repo's `.gitignore` already ignores `.claude/worktrees/`, the folder
where Claude Code and [[crew]] leads put agent worktrees, so they never
show up as untracked files.

## Make one

Fetch first, so your branch starts from what is really on `main`:

```sh
git fetch origin
git worktree add ../wt-my-change -b fix/my-change origin/main
cd ../wt-my-change
```

Branch names follow [[Pull Request Flow#Branches|the branch conventions]]:
`feat/`, `fix/`, `docs/`, `perf/` or `chore/` plus a slug.

Everything in the repo is run from the repo root of your worktree:
`make standards`, `make check-<app>`, `make test-affected`. They work in a
worktree exactly as in the main checkout. Build output (`target/`,
`node_modules/`) is per worktree, so the first build in a new one is cold.

> [!tip] Selection compares to `origin/main`
> `make test-affected` and the CI scripts diff against `origin/main`
> (see [[Testing Overview]]). Branching from a stale local `main` makes
> them test more than you changed, and can hide conflicts until CI.

## Keep it current

If `main` moves while your PR is open, rebase onto it in the worktree:

```sh
git fetch origin
git rebase origin/main
git push --force-with-lease
```

A PR with merge conflicts never starts CI, so check for conflicts while you
wait on a review ([[Merge Flow]]).

## Clean up

After the PR is merged (the repo deletes the remote branch on merge):

```sh
git worktree remove ../wt-my-change   # refuses if there is uncommitted work
git worktree prune
```

Never use `git worktree remove --force` on a worktree you didn't make: it
throws away uncommitted work without asking. [[crew]] follows the same rule
when it cleans a retired lead's folder (`crew/README.md`).

## In crew

[[crew]] leads apply this pattern per task: one worktree at
`.claude/worktrees/<NN-task>` inside the lead's own project folder, on a
branch named `<project>/<NN-task>`, and never a worktree outside that
folder. The prompt that says so is `crew/tui/prompts/lead.md`.

## Related

- [[Agent Onboarding]] — the rule in context.
- [[Pull Request Flow]] — what happens after you push.
- [[DEVELOPMENT]] — running apps from a checkout.
