---
title: Release Pipeline
tags: [devops, release]
created: 2026-12-17
updated: 2026-12-17
---

# Release Pipeline

The `release` workflow (`.github/workflows/release.yml`) turns every push
to `main` into published releases for the apps that changed. It is
continuous delivery with no human step. This note walks the per-app flow:
plan, tag, draft, build, publish, mirror, tap. Hub: [[DevOps]]. Home:
[[Home]].

The authoritative contract is [[RELEASING]]. This note explains the shape
and the reasons behind it.

## Triggers

- **Push to `main`**: the normal path, after a [[Merge Flow|merge]].
- **`workflow_dispatch`** with `apps` = `all` or a comma list: a manual
  re-release that forces those apps to count as changed.

## The flow

```
 push to main
     |
     v
 +-----------------------------+
 | plan + tag + draft          |  ubuntu
 |  plan.mjs: versions, stale  |
 |   check, delete leftovers,  |
 |   push beagle-<app>-vX.Y.Z  |
 |  draft.sh: draft release    |
 +-----------------------------+
     |  per app that releases (in parallel)
     v
 +-----------+   +-----------+   +-----------+   +-----------+
 | cli       |   | rca       |   | workflows |   | tandem    |
 | cli-build |   | rca-cli   |   | wf-cli    |   | tandem-   |
 |           |   | rca-desk  |   | wf-desk   |   |  desktop  |
 |           |   | rca-web   |   |           |   |           |
 +-----------+   +-----------+   +-----------+   +-----------+
     |  all builds for that app succeeded?
     v
 +-----------------------------+
 | <app>-publish               |  _release-publish.yml
 |  publish.sh: un-draft,      |
 |   mirror -> beagle-<app>-   |
 |   latest                    |
 |  homebrew job: render tap   |
 +-----------------------------+
```

Each app's publish needs only that app's builds, so a failed Tandem
Windows build does not hold back the `beagle` CLI.

## 1. Plan, tag, draft

`scripts/release/plan.mjs` gathers tags, the GitHub release list and PR
labels, then applies the rules in `scripts/release/lib.mjs` (see
[[Versioning and Release Labels]]). For each app it outputs `<app>`,
`<app>_tag` and `<app>_version`. Then it:

1. deletes unpublished leftover tags and drafts above each app's last
   published version (so their numbers can be reused);
2. tags the commit and pushes the new tags.

`scripts/release/draft.sh` then creates one **draft** release per app,
titled `Beagle <App> vX.Y.Z`, with install notes and GitHub-generated notes
for the PRs since the app's previous tag. Creating the draft before any
build means every build job uploads into the same release. The script is
idempotent: a re-run finds and reuses the existing release.

## 2. Build

Builds check out **the tag, not the branch**, so a re-run rebuilds exactly
what was tagged. Each build stamps the version first (`set-version.mjs`,
never committed).

| Reusable workflow | Builds | Uploads |
| --- | --- | --- |
| `_release-cli.yml` | Rust CLIs, one job per target: `aarch64-apple-darwin`, `x86_64-apple-darwin` (both on macOS runners), `x86_64-unknown-linux-musl` | `<prefix>-<target>.tar.gz` + `.sha256` |
| `_release-tauri.yml` | Tauri desktop apps via tauri-action, per platform (macOS arm/intel, Linux, Windows for Tandem) | versioned bundles, signed updater bundles, `latest.json`, stable-named installers + `.sha256` |
| inline `rca-web` job | Docker image for the rca site | `ghcr.io/<owner>/beagle-rca-web:<version>` and `:latest` |

Details worth knowing:

- **Release marker.** `_release-cli.yml` sets `BEAGLE_RELEASE_TARGET` to
  the target triple. That is what makes `beagle` know it is a release build
  and allows it to update itself (see [[Install and Update]]).
- **Companion binary.** The `cli` tarball also carries rca's
  `beagle-agentd`, built with the same version (the `extra-*` inputs). It
  is deprecated and stays only so services installed before the switch keep
  working.
- **Sidecar.** Tandem ships `tandem-cli` inside its app bundle.
  `scripts/release/stage-sidecar.sh` builds it per target and declares it in
  `tauri.conf.json` on the runner only.
- **macOS signing.** On Apple targets, `scripts/release/sign-macos.sh` runs
  before packaging. Without the signing secrets it warns and leaves the
  binaries ad-hoc signed. See [[Secrets and Signing]].
- **Smoke test.** On native targets (Linux, and arm64 macOS) each binary's
  `--version` must report the release version.
- **No fail-fast.** One target failing does not cancel the others.

## 3. Publish

`_release-publish.yml` runs only when every build for that app succeeded.
If any build failed or was cancelled, the draft stays hidden and nothing
reaches users.

`scripts/release/publish.sh`:

1. un-drafts the versioned release (`make_latest=false`);
2. downloads its stable-named assets and `latest.json`;
3. uploads them onto the rolling `beagle-<app>-latest` release, replacing
   what was there, and rewrites its notes to point at the new version.

The mirror gives fixed URLs that never change:
`.../releases/download/beagle-<app>-latest/<asset>`. The Homebrew casks,
Tandem's install scripts, and each desktop app's updater read from it.

## 4. Homebrew tap

A second job in `_release-publish.yml` checks out
`beagle-tools/homebrew-tap`, runs `scripts/release/homebrew.sh` to render
that app's formula and copy its casks, commits `beagle-<app> X.Y.Z` and
pushes. Up to four apps publish in parallel into the same tap, so the push
retries with a rebase up to five times. With no tap secret configured, it
warns and skips. Details: [[Homebrew Tap]].

## Concurrency: one run at a time

```
concurrency: release-main, cancel-in-progress: false
```

Release runs never overlap. GitHub keeps **one running and one waiting**;
a newer push replaces the waiting run, which ends `cancelled`. Bursts of
merges therefore produce many cancelled release runs. Nothing is lost:

```
 merge A --> run A (running)
 merge B --> run B (waiting)
 merge C --> run C (waiting), run B cancelled
 run A done --> run C plans from each app's LAST PUBLISHED release,
                so it releases B's and C's changes together
```

A run that wakes up after `main` moved on skips (the stale check) and
leaves the work to the newer run.

## When something goes wrong

| Symptom | What it means | What to do |
| --- | --- | --- |
| Run `cancelled`, no jobs failed | Replaced in the queue | Nothing. |
| Run `failure`, macOS jobs `cancelled` with no runner | GitHub never gave them a runner | See [[Release Retry and Runner Capacity]]. |
| A real build failure | Code or toolchain problem | Fix on `main`; the next merge (or a dispatch) releases. |
| Release published, tap unchanged | No tap secret, or the push lost the race 5 times | Check the `homebrew tap` job log. |
| Need to re-release `main` | - | Actions, release, Run workflow, `apps` = the app. |

For rollback and pulling a broken release, see [[RELEASING]] ("Manual
re-release and rollback"). Prefer fixing forward.

## Related

- [[Versioning and Release Labels]], [[Homebrew Tap]],
  [[Secrets and Signing]], [[Release Retry and Runner Capacity]].
- [[Install and Update]]: the other end of the pipe.
- [[The beagle Binary]]: what the `cli` app is.
