---
title: Merge Flow
tags: [devops, merge, github]
created: 2026-12-17
updated: 2026-12-17
---

# Merge Flow

A merge to `main` is a release (see [[Release Pipeline]]), so the rules for
merging are the last safety check before users get the code. This note
covers what GitHub requires and how merges actually happen. Hub:
[[DevOps]]. Home: [[Home]].

For writing and opening the PR itself, see [[Pull Request Flow]] and
[[SDLC]].

## What `main` requires

`main` is protected by a repository ruleset. As of this writing it
requires:

| Rule | Effect |
| --- | --- |
| Pull request | No direct pushes; every change arrives through a PR. |
| 1 approving review | Someone other than the author must approve. |
| Squash merge only | Each PR lands as one commit on `main`. |
| Required check `gate` | The [[CI Pipeline]]'s `gate` job must be green. The branch does not need to be up to date with `main` first. |
| No force push, no deletion | `main`'s history is append-only. |

The repository owner is a bypass actor on this ruleset.

These settings live in GitHub, not in the repo (checked 2026-12-17). Check
them with `gh api repos/<owner>/<repo>/rulesets` if they may have changed.

## Why merges use `--admin`

This is a small, mostly single-maintainer repo where much of the work is
done by coding agents acting as the owner's account. A PR author cannot
approve their own PR, so the one-review rule can never be met for the
owner's own PRs. The owner merges them by bypassing the ruleset:

```sh
gh pr merge <N> --squash --admin
```

The bypass skips the review requirement. **It does not make a red `gate`
acceptable.** The working agreement is: merge with `--admin` only when
`gate` is green. Agents follow the rule in [[SDLC]]: never merge with
`--admin` unless the owner has said to for that repo.

```
 PR opened --> CI runs --> gate green? --no--> fix, push, wait
                              |
                             yes
                              v
              merge conflicts? --yes--> rebase on main, push (CI re-runs)
                              |
                              no
                              v
              gh pr merge --squash --admin   (owner, or an agent told to)
                              |
                              v
                     push to main --> release workflow
```

## Things that block a merge

- **Merge conflicts stop CI from starting.** GitHub runs `pull_request`
  workflows on a test merge commit. When the PR conflicts with `main`,
  there is no merge commit, so no CI run appears at all. A PR that sits with
  no checks is usually a conflicting one. Check with
  `gh pr view <N> --json mergeable,mergeStateStatus` and rebase.
- **A red `standards` job from commit emails.** Every commit must use a
  GitHub noreply address. Fix `user.email` and rewrite the commits; see
  `scripts/check-commit-email.sh`.
- **A cancelled job.** `gate` treats `cancelled` as red. Re-run the
  cancelled job or push again.

## What to set before merging

The PR's `release:*` label decides the version bump. After the merge the
version is cut and cannot be changed by relabeling. See
[[Versioning and Release Labels]].

## After the merge

- `ci` runs again on `main`, this time testing every package.
- `release` starts (or queues) and releases the changed apps.
- The branch is deleted automatically.

Watch the release with `gh run list -w release -L 3` and
`gh run watch <id>`. If it ends with cancelled macOS jobs, read
[[Release Retry and Runner Capacity]] before re-running anything.

## Related

- [[CI Pipeline]], [[Change Detection]].
- [[Pull Request Flow]], [[Agent Onboarding]].
- [[Known CI Flakes]].
