---
title: Delivery Flow
tags: [devops, overview]
created: 2026-12-17
updated: 2026-12-17
---

# Delivery Flow

This note follows one change from a branch to a running binary on a
user's Mac. It exists so an agent arriving cold can see every stage, who
owns it, and where its source lives. Hub: [[DevOps]]. Home: [[Home]].

The short version: **merging to `main` is releasing.** There is no release
branch, no version bump commit and no release PR.

## The whole path

```
 1. BRANCH        <type>/<N>-<slug>, local `make check-<app>` + `make standards`
        |
        v
 2. PULL REQUEST  labels: app:*, release:major|minor|patch (optional)
        |
        v
 3. CI            .github/workflows/ci.yml
        |           changes -> standards + only the touched apps' gates
        |           gate    -> green only if every gate that ran is green
        v
 4. MERGE         squash only, needs `gate` + 1 approval (owner bypasses: --admin)
        |
        v
 5. RELEASE       .github/workflows/release.yml (push to main)
        |
        +--> plan:    which apps changed since their LAST PUBLISHED release?
        |             version = last published + bump from PR labels
        |             push tag beagle-<app>-vX.Y.Z, create DRAFT release
        |
        +--> build:   CLI tarballs (macOS arm64/x64, Linux musl)
        |             Tauri desktop apps (macOS, Linux, Windows for Tandem)
        |             rca web image (GHCR)
        |
        +--> publish: un-draft, mirror assets onto beagle-<app>-latest
        |
        +--> tap:     render formula / copy casks into beagle-tools/homebrew-tap
        v
 6. USER'S MAC
        |   brew upgrade beagle-tools/tap/beagle   (Homebrew install)
        |   beagle update                          (tarball install, or wraps brew)
        |   in-app Update button                   (desktop apps, Tauri updater)
        v
 7. SERVICES      beagle serve, agentd, rca agent restart onto the new binary
```

## Stage by stage

| Stage | Owner | Source of truth | Note |
| --- | --- | --- | --- |
| Branch + local checks | author / agent | `Makefile`, `scripts/ci/*.sh` | [[DEVELOPMENT]], [[Working in a Worktree]] |
| PR + labels | author / agent | `.github/pull_request_template.md`, `scripts/github/labels.sh` | [[Pull Request Flow]], [[Versioning and Release Labels]] |
| CI | GitHub Actions | `.github/workflows/ci.yml` | [[CI Pipeline]], [[Change Detection]] |
| Merge | repo owner | the `main` ruleset | [[Merge Flow]] |
| Release | GitHub Actions | `.github/workflows/release.yml`, `scripts/release/` | [[Release Pipeline]] |
| Retry | GitHub Actions | `.github/workflows/release-retry.yml` | [[Release Retry and Runner Capacity]] |
| Tap | GitHub Actions | `packaging/homebrew/`, `scripts/release/homebrew.sh` | [[Homebrew Tap]] |
| Install / update | user | `beagle/src/selfupdate/` | [[Install and Update]] |
| Service handoff | the daemons themselves | `utils/src/binwatch.rs` | [[Services on Upgrade]] |

## What "an app" means here

The release system knows four apps. Each has its own version line and tag
prefix. The keys are release names and stay fixed even when folders move.

| App key | What ships | Folder |
| --- | --- | --- |
| `cli` | the unified `beagle` binary (plus the deprecated `beagle-agentd`) | `beagle/` and every crate it links |
| `rca` | the standalone rca CLI (deprecated), the Beagle desktop app, the rca web image | `rca/` |
| `workflows` | the standalone agentd binaries (deprecated) and the Agentdesk desktop app | `agent/` |
| `tandem` | the Tandem desktop app, with `tandem-cli` inside it | `tandem/` |

Most users only need `cli`: one `beagle` binary holds every tool (see
[[The beagle Binary]]). The list of apps lives in `APPS` in
`scripts/release/lib.mjs` and per-app names in `scripts/release/apps.sh`.

## What is not delivered by this pipeline

- **The iPhone app.** There is no App Store or TestFlight build. CI only
  checks it; each user builds it from Xcode. See [[iOS App Builds]].
- **Docs-only changes.** They run no app gates and release nothing. See
  [[Change Detection]].
- **CI and script changes.** They re-run every gate but release nothing on
  their own. See [[Versioning and Release Labels#What releases an app]].

## Timing in practice

A merge usually reaches the tap within roughly 15 to 30 minutes. Almost all
of that is waiting for and running macOS jobs. When GitHub's hosted macOS
runners are short, a release can stall or end with cancelled jobs; see
[[Release Retry and Runner Capacity]].

> NEEDS VERIFICATION: the 15 to 30 minute range comes from recent run
> timings, not from anything the code guarantees.
