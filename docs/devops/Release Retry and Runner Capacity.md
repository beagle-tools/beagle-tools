---
title: Release Retry and Runner Capacity
tags: [devops, release, ci, macos]
created: 2026-12-17
updated: 2026-12-17
---

# Release Retry and Runner Capacity

Most release jobs run on GitHub's hosted macOS runners, and those are
sometimes in short supply. This note explains what a shortage looks like,
what the automatic retry does and does not do, and what is safe to re-run
by hand. Hub: [[DevOps]]. Home: [[Home]].

## What a shortage looks like

Every release of `cli`, `rca`, `workflows` or `tandem` needs at least two
macOS jobs (arm64 and x86_64). When runners are short:

- jobs sit queued for a long time; runs log an annotation that macOS arm64
  runners have longer queue times;
- some jobs are **cancelled without ever starting**: no runner name, no
  steps. GitHub's message is "The job was not acquired by Runner of type
  hosted even after multiple attempts". In recent history it has mostly
  hit the arm64 jobs, but x86_64 jobs have been hit too;
- the app's publish job then does not run, so the release stays an
  unpublished **draft** and nothing half-built ships. Other apps in the
  same run still publish.

The run ends `failure` (or `cancelled`).

## What happens next, automatically

`.github/workflows/release-retry.yml` runs whenever a `release` run
completes as `cancelled` or `failure`, and calls
`scripts/release/retry.mjs <run id>`. The rule is `decideRetry`, unit
tested in `retry.test.mjs`:

```
 release run ended cancelled/failure
   |
   v
 any job cancelled/failed with no runner and no steps?
   |  no  --> do nothing (a real build failure stays red)
   v  yes
 another release run queued / waiting / in progress?
   |  yes --> do nothing, log a warning: that run releases these apps
   v  no
 run already at attempt 3?
   |  yes --> do nothing, log a warning: re-run by hand later
   v  no
 gh run rerun <id> --failed
   (re-runs the failed jobs and the jobs that depend on them,
    e.g. the app's publish; the plan job is NOT re-run)
```

Why "a newer run is pending" is enough: the newer run plans from each
app's **last published** release, so it includes this run's changes. It
also deletes this run's leftover drafts and tags and reuses their version
numbers (see [[Versioning and Release Labels#How the version is chosen]]).

## Why many release runs show "cancelled"

The `release-main` concurrency group keeps one run going and one waiting.
Each new merge replaces the waiting run, which ends `cancelled` with no
jobs. During a burst of merges, most release runs look like this. That is
normal and loses nothing; see [[Release Pipeline#Concurrency: one run at a time]].

## Can a retry publish the wrong commit or version?

This has happened once. On 2026-12-11, `beagle-cli-v0.33.0` was first
published from an older commit than the run's head: the tag pointed at an
earlier `main` commit, during a stretch of cancelled arm64 builds and
re-runs. It was corrected by a manual `workflow_dispatch` of
`release.yml` with `apps=cli`, which re-tagged `v0.33.0` at the
then-current `main` and rebuilt the assets; the Homebrew tap's sha then
matched the rebuilt asset. The pipeline has three guards against it:

1. **The plan is not re-run.** `--failed` re-runs only failed jobs; the
   plan job succeeded, so the version and tag come from the original plan.
2. **Builds check out the tag**, not `main`, so a re-run builds what that
   tag names.
3. **The stale-main check.** If the plan job itself is ever re-run at a
   commit that `main` has moved past, and that commit has no release tag
   of its own, the plan skips every app.

With those in place, reading `scripts/release/plan.mjs`, `lib.mjs` and
`retry.mjs` as they are now, an **automatic** retry should not release an
older commit under a new version number.

Hazards that remain, mostly from **manual** re-runs:

| Situation | What can happen |
| --- | --- |
| Re-running an old release run (any jobs) after newer releases published | The old run's publish job mirrors its (older) version onto `beagle-<app>-latest` and re-renders the Homebrew formula at that older version. The tap and mirror go backwards until the next release. Users are not downgraded automatically, but new installs get the old version. |
| "Re-run all jobs" on an old run whose commit still carries its tag | The plan sees "already tagged" and rebuilds and republishes that old version, with the same effect as above. The stale check does not apply to an already-tagged commit. |
| A newer merge lands in the seconds between the retry's check and its re-run | Both runs proceed in turn. The newer one may already have replaced the tag that the retried jobs then build and upload. |
| Pushing tags from a clone with stale local tags | Recreates deleted tags at old commits. Example: a `beagle-workflows-v0.4.4` tag on `origin` points at a commit older than `v0.4.3` and has no release. Harmless today because it is below the last published version, but confusing. |

## What to do by hand

| Situation | Do |
| --- | --- |
| The retry warned "newer run pending" | Nothing. Check that the newer run published. |
| The retry gave up at attempt 3 | Wait for runners, then re-run the failed jobs of that run **only if no newer release run has started since**. Otherwise just wait for, or trigger, a new release. |
| Unsure whether a newer run exists | Prefer a fresh run: Actions, release, Run workflow, `apps` = the app. It plans from the last published release and cleans up leftovers. |
| Mirror or tap went backwards | Re-run the publish job of the newest good release's run, or dispatch a new release. |

Rule of thumb: **re-run only the newest release run.** For anything older,
dispatch a new one.

## Why not use self-hosted or fewer macOS jobs?

The repo uses GitHub-hosted runners only; there is no self-hosted runner
configuration. Both macOS architectures are built natively from
`macos-latest`. CI keeps its own macOS usage small for the same reason:
the `ios` gate runs only for iOS paths (see [[Change Detection]]).

## Related

- [[Release Pipeline]], [[Known CI Flakes]].
- [[RELEASING]] ("Jobs that never got a runner").
