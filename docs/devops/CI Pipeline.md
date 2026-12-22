---
title: CI Pipeline
tags: [devops, ci]
created: 2026-12-17
updated: 2026-12-22
---

# CI Pipeline

The `ci` workflow (`.github/workflows/ci.yml`) is the one CI pipeline for
the whole monorepo. It exists to answer a single question: **is this change
safe to merge?** Its answer is the `gate` job. Hub: [[DevOps]]. Home:
[[Home]].

It runs on every pull request and on every push to `main`. Local `make`
targets run the same scripts in the same order, so a green `make check`
predicts a green CI run (see [[DEVELOPMENT]] and [[TESTING]]).

## Job graph

```
                 +------------------+
                 |     changes      |  which apps does this diff touch?
                 +------------------+  (docs-only? -> nothing selected)
                          |
     +--------------------+-------------------------------+
     |          |              |            |             |
     v          v              v            v             v
   rust     tandem-*        rca-*        agent-*         ios
  (root    desktop-rust   desktop-rust  desktop-rust   (macOS
  cargo    frontend       desktop-fe    frontend        runner)
  wkspc)                  web, web-image
     |          |              |            |             |
     +----------+--------------+------------+-------------+
                          |
   standards  ------------+   (always runs, no `needs`)
                          v
                 +------------------+
                 |       gate       |  if: always()
                 +------------------+  red if any job failed OR was cancelled
```

`standards` does not depend on `changes`, so it runs for every diff,
including docs-only ones.

## The jobs

| Job | Runs when | What it does |
| --- | --- | --- |
| `changes` | always | Runs `scripts/ci/docs-only.mjs`, then a path filter. Outputs one flag per app. See [[Change Detection]]. |
| `standards` | always | 400-line rule, affiliation guard, noreply commit emails, `scripts/check-standards.mjs`, and unit tests for the CI and release scripts. |
| `rust` | any app flag set | `_rust.yml` on the root cargo workspace (every crate except the Tauri shells). |
| `tandem-desktop-rust`, `tandem-frontend` | `tandem` | Tandem's Tauri shell workspace and its frontend. |
| `rca-desktop-rust`, `rca-desktop-frontend`, `rca-web`, `rca-web-image` | `rca` | Beagle desktop shell, its frontend, the web site, and a build-only Docker image. |
| `agent-desktop-rust`, `agent-desktop-frontend` | `agent` | Agentdesk shell and frontend. |
| `ios` | `ios` | BeagleKit and the iPhone app on a macOS runner. See [[iOS App Builds]]. |
| `gate` | always (`if: always()`) | Fails if any needed job's result is `failure` or `cancelled`. Skipped jobs are fine. |

## Reusable gates

Two reusable workflows hold the per-workspace steps. Both are thin: the
real steps live in shell scripts so `make` can run them too.

| Workflow | Script | Steps |
| --- | --- | --- |
| `_rust.yml` | `scripts/ci/rust.sh <dir>` | rustfmt check, clippy with `-D warnings`, tests (run once, under `cargo llvm-cov`, which `_rust.yml` installs at a pinned version), rustdoc with `-D warnings`, all `--locked`. Installs Tauri's Linux libraries when `tauri: true`. |
| `_frontend.yml` | `scripts/ci/frontend.sh <dir>` | frozen pnpm install, prettier, eslint, typecheck, vitest (with coverage), production build, Playwright e2e (Chromium). |

On pull requests `_rust.yml` gets `affected-base: origin/<base>`, so
`rust.sh` tests only the cargo packages the diff reaches. Pushes to `main`
test everything. fmt, clippy and doc always cover the whole workspace.
Details in [[Change Detection#Inside a Rust gate]].

## Coverage report

Every Rust, frontend and `ios` job ends with
`.github/actions/coverage-report`: it writes the gate's coverage table
(`target/coverage/<gate>.json`, from `scripts/ci/coverage.mjs`) to the job
summary. On a push to `main` it uploads that file as the artifact
`coverage-<gate>` (kept 90 days). On a pull request it first downloads the
newest unexpired `coverage-<gate>` from `main` (via the API, which is why
the workflows grant `actions: read`) and adds a "vs main" column; if there
is none, the column is left out.

It is report only: every step is `continue-on-error`, and nothing about a
number can turn `gate` red. A partial Rust run (only the affected packages)
reports only the packages that ran. What counts and what may be excluded:
[[TESTING]] §10.

## The `standards` job

These checks protect the repo as a whole rather than one app:

- `scripts/check-file-length.sh`: no source file over 400 lines.
- `scripts/check-affiliation.sh`: no employer or client names. The patterns
  come from a repository secret, never from the repo. Fork PRs get no
  secrets, so they skip this step.
- `scripts/check-commit-email.sh`: every commit since `origin/main` uses a
  GitHub noreply address. Also skipped for fork PRs.
- `scripts/check-standards.mjs`: shared config has not drifted per app,
  folder layout rules ([[LAYOUT]]), TUI, iOS and Swift standards.
- `node --test` over `scripts/ci/*.test.mjs`, `scripts/release/*.test.mjs`
  and `beagle/scripts/*.test.mjs`: the release planner and retry rules are
  unit tested here.

See [[CODING_STANDARDS]] and [[Coding Standards Overview]] for the rules
themselves.

## Why one `gate` job

Branch protection requires exactly one check, `gate`. That avoids two
problems:

1. **Skipped jobs never block.** A PR that only touches `tandem/` skips the
   rca and agent gates. If those were required checks, the PR would wait
   forever for checks that never report.
2. **Adding a gate is one edit.** A new job is added to `gate`'s `needs`
   list; the repository's required-check settings do not change.

The cost: `gate` treats `cancelled` as red. A run cancelled by a newer
push shows a red `gate` on the older commit. That is expected; only the
newest run on a branch matters. See [[Known CI Flakes]].

## Concurrency

```
concurrency: ci-<git ref>, cancel-in-progress: true
```

A new push to the same PR branch (or to `main`) cancels the running CI for
that ref. On `main` this happens often during bursts of merges; the
cancelled runs are harmless because CI on `main` is not what triggers a
release (the separate `release` workflow is). See [[Release Pipeline]].

## Actions are pinned

Every third-party action is pinned to a full commit SHA with its tag in a
comment. A moved tag cannot change what runs with write access. The
upgrade procedure is in [[RELEASING]] ("Actions are pinned").

## Related

- [[Change Detection]]: the path filter and test selection.
- [[Merge Flow]]: how `gate` becomes a merge.
- [[Known CI Flakes]]: red runs that are not your change.
- [[Testing Overview]] and [[TESTING]]: what tests to write.
