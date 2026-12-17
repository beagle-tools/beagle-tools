---
title: Pull Request Flow
tags: [guides, workflow, git, github]
created: 2026-12-17
updated: 2026-12-17
---

# Pull Request Flow

Every change to beagle-tools reaches users the same way: a branch, a pull
request, a green CI `gate`, a squash merge to `main`, and an automatic
release of only the apps that changed. This note walks that path and the
conventions for commits and PR descriptions. The full process, including
the issue skills, is in [[SDLC]].

Part of [[Guides]]. Back to [[Home]].

## The path

```text
 worktree branch from origin/main          ([[Working in a Worktree]])
        │  make standards + make check-<app>   (local, same as CI)
        ▼
 push ──▶ PR (template, release:* label)
        │
        ▼
 CI: changes ─▶ standards + only the affected app gates ─▶ gate
        │                                                  │ green
        ▼                                                  ▼
 1 approving review required ── or ──▶ admin squash-merge (maintainer's call)
        │
        ▼
 main ──▶ release workflow ──▶ beagle-<app>-vX.Y.Z for each changed app
```

## 1. Branch

Work in a worktree branched from a fresh `origin/main`, never in the main
checkout ([[Working in a Worktree]]).

### Branches

Name the branch `<type>/<slug>`, where type is `feat`, `fix`, `docs`,
`perf` or `chore` ([[CODING_STANDARDS]] §5). When the work comes from a
GitHub issue, the issue skills use `<type>/<N>-<slug>` ([[SDLC]]).

## 2. Commit

- **Conventional Commits, scoped by app**: `feat(crew): …`, `fix(rca): …`,
  `chore(utils): …`, `docs: …`, `ci(release): …`. The scope is the tool or
  shared area the change touches.
- **A GitHub noreply email** as author and committer. `make standards`
  fails anything else (`scripts/check-commit-email.sh`).
- **No employer or private names** in the message either; the affiliation
  guard checks commit metadata too.

### Attribution trailers

Commits made with an AI coding agent end with git trailers that credit it.
The pattern on `main`:

- a `Co-Authored-By:` trailer naming the agent and model, with the
  vendor's noreply address (never a personal email);
- often a second trailer linking the agent session that made the change.

Because PRs are squash-merged, GitHub folds every commit's body, and its
trailers, into the one commit on `main`, and adds its own
`Co-authored-by:` lines at the end. Write the trailers on your own commits
and leave GitHub's alone.

## 3. Open the PR

Use the template (`.github/pull_request_template.md`). The title follows
the same Conventional Commits form as a commit. The body answers:

| Section | What goes there |
|---|---|
| What | What changed, in a few bullets |
| Why | The problem; link the issue (`Closes #N`) |
| How tested | Commands run and their results, new tests, flows exercised |
| Release label | Which `release:*` label and one line why |
| Notes for reviewers | Format or IPC migration notes, a new dependency's justification, follow-ups |

PRs written with an AI agent end the description with a short
"generated with" line naming the tool. Keep PRs small and single-purpose:
a change to a data format, its store and its renderer is three PRs.

## 4. Labels

| Label | When |
|---|---|
| `release:patch` / `release:minor` / `release:major` | Any PR that changes an app. It sets the semver bump the merge cuts. No label means patch |
| `app:*` | The one app the PR changes, per [[SDLC]] and the template |

The release workflow reads the **PR's** `release:*` label at merge time.
Fix a wrong label before merging; afterwards the version is already cut.
Docs-only PRs don't release, so they need no release label. See
[[Versioning and Release Labels]].

> ⚠️ NEEDS VERIFICATION: [[SDLC]], `CONTRIBUTING.md` and the PR template ask
> for one `app:*` label, but recent merged PRs carry only `release:*`
> labels, and `scripts/github/labels.sh` still lists `app:workflows` (the
> tool is now `agent/`). Treat `release:*` as the label that matters.

## 5. CI

`.github/workflows/ci.yml` runs on every PR. The `changes` job decides
which app gates run; `standards` always runs; the `gate` job fails if any
gate that ran failed or was cancelled. **`gate` is the only required
check.** Green means mergeable. See [[CI Pipeline]] and [[Change Detection]].

While you wait:

- Watch with `gh pr checks --watch`.
- A PR with merge conflicts never starts CI. Check its merge state and
  rebase onto `origin/main` right away if it conflicts.
- Fix a red gate by fixing the code, never by weakening a check. Some
  failures are known flakes: [[Known CI Flakes]].

## 6. Merge

`main` is protected by a ruleset:

- squash merges only;
- the `gate` check must pass;
- **one approving review is required**;
- no force pushes or deletions of `main`.

A PR author can't approve their own PR, so a solo maintainer's PRs can
only merge with admin rights. In practice, once `gate` is green, the
maintainer (or an agent the maintainer has explicitly allowed) merges with
an admin squash merge:

```sh
gh pr merge <n> --squash --admin
```

Agents **never** use `--admin` on their own initiative ([[SDLC]], "Who
does what"). The merged branch is deleted automatically. More in
[[Merge Flow]].

## 7. Release

The merge to `main` starts the release workflow. It releases **only the
apps whose release-relevant paths changed** (an app's folder minus its
Markdown and `docs/`, plus `utils/` and the toolchain, which every app
compiles in). Each app gets its own tag, `beagle-<app>-vX.Y.Z`, a GitHub
release, and an update in the Homebrew tap. Users then update with
`brew upgrade` or the desktop app's Update button. See [[Release Pipeline]],
[[Homebrew Tap]] and [[Install and Update]]. If a release fails, see
[[Release Retry and Runner Capacity]].

## Related

- [[Agent Onboarding]] — the rules to know before your first PR.
- [[Coding Standards Overview]] and [[Testing Overview]] — what the gate
  checks.
- [[RELEASING]] — the full release reference.
