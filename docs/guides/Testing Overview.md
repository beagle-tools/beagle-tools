---
title: Testing Overview
tags: [guides, testing]
created: 2026-12-17
updated: 2026-12-22
---

# Testing Overview

Every app in beagle-tools is tested the same way, and the tests are part of
the merge gate. This note is a summary of [[TESTING]] (`docs/TESTING.md`),
which is the source of truth and is written to be followed literally.

Part of [[Guides]]. Back to [[Home]].

## The contract

The CI `gate` decides whether a change can merge. But a change whose tests
don't prove its behavior is **not done**, even when the gate is green.

## Fakes only: the rules for every test

Unit tests never touch the real world. Anything slow or outside the process
is injected and faked.

| Never | Instead |
|---|---|
| Real network (HTTP, DNS, other hosts) | Inject a client or trait and fake it, or feed recorded bytes to the parser. A loopback socket the test creates itself is fine |
| Sleeping or wall-clock waits | Channels, paused tokio time, an injected clock, vitest fake timers, Playwright's auto-waiting `expect` |
| Your home dir, `~/.config`, real app data, the repo checkout | A temp dir; code takes its base dir as a parameter or env override |
| A TTY, a GUI, real agents, `gh`, `git push`, tmux | A `TestBackend` buffer for TUIs; a tiny `sh -c 'echo …'` fixture or a fake behind a trait |
| Order, time, timezone, locale or hash-order dependence | Deterministic inputs; each test builds its own state |
| Snapshot tests | Inline expected values; assert behavior, not implementation |
| `.only`, `.skip`, `#[ignore]` without an issue link | Fix or delete the test |

Test code follows the same lints as everything else. Rust test modules may
allow `unwrap`/`expect`/`panic` with a comment saying why; nothing else is
relaxed.

## What a change must ship with

| Change | Tests |
|---|---|
| New logic | Happy path, every error branch, and the edges (empty, one, many, max) |
| Bug fix | A regression test that **fails without the fix** (run it once to prove it) |
| IPC contract change | Rust serde test pinning the JSON, the TS type guard test, and the e2e mock fixture, all in one PR |
| Data format change | Round-trip, the previous format still loads, invalid input is rejected |
| New UI screen | Component tests plus an e2e spec reaching it from app start |
| Pure refactor | None new; existing tests pass **unchanged** |

## The layers, and what runs where

```text
                       local                         CI (.github/workflows/ci.yml)
 Rust unit/integ/doc ─ make test-affected ─┐
 proptest            ─ make check-rust     ├─▶ scripts/ci/rust.sh  ─▶ rust, *-desktop-rust jobs
 TS vitest           ─ make check-<app>    ├─▶ scripts/ci/frontend.sh ─▶ *-frontend, rca-web jobs
 Playwright e2e      ─ make e2e-<app>      ┘
 Swift tests        ─ make check-ios      ──▶ scripts/ci/ios.sh   ─▶ ios job (macOS runner)
 CI/release scripts  ─ make standards      ──▶ node --test          ─▶ standards job
                                                                    └──▶ gate (the one required check)
```

| Layer | Lives in |
|---|---|
| Rust unit | `#[cfg(test)] mod tests` beside the code, or `tests/<module>.rs` once the file nears 400 lines |
| Rust integration | `<crate>/tests/*.rs`, public API only |
| Rust doc-tests | Examples on public `utils/` APIs |
| Property tests | `proptest`, beside the unit tests |
| TS unit / component | `src/**/*.test.ts(x)` with vitest and Testing Library |
| Browser e2e | `e2e/*.spec.ts`, Playwright, Chromium only, against mocked Tauri IPC |
| CI scripts | `scripts/ci/*.test.mjs`, `node:test` |

Frontends run e2e against `vite --mode e2e`, which installs `mockIPC`
fixtures. The mock is never in the production bundle, and an unmocked
command fails loudly.

## How CI picks which tests run

Selection happens at two levels, both automatic:

1. **Apps.** CI's `changes` job skips the gates of apps the diff doesn't
   touch. Shared paths (`utils/`, `scripts/`, `standards/`, the toolchain,
   CI files) run every app. A docs-only change runs only `standards` and
   `gate`. See [[Change Detection]].
2. **Cargo packages.** On a pull request, `scripts/ci/affected.mjs` maps
   changed files to their packages, adds everything that depends on them
   (across workspaces), and tests only those. Lockfile, toolchain, script
   or CI changes test the whole workspace; so does every push to `main`.

The consequence: **a test only protects code inside, or upstream of, its
own package.** Put the test in the crate that owns the behavior.

Formatting, clippy and docs always cover the whole workspace. Frontends
always run their full suites when their gate runs.

## Coverage: reported, never a blocker

The goal is 100% line coverage everywhere, but CI only **reports** it: each
Rust, frontend and iOS job writes a per-crate / per-app / per-target table to
its job summary, with the change vs `main` once `main` has a report. A
coverage number never fails a job (the older Swift library floors are the
one exception). Rust runs its tests once, under `cargo llvm-cov`; vitest
always measures; the iPhone app counts its UI tests.

Only three things may be left out, each marked in the code so it is
countable: `main()` launchers, test mocks and helpers, and the thin layer
that really calls tmux, launchd, GitHub, the network and the like. Rust
marks them with `// LCOV_EXCL_LINE` or `// LCOV_EXCL_START` … `STOP`;
TypeScript with `/* v8 ignore … */`. Details in [[TESTING]] §10.

## Running tests locally

From the repo root (the `Makefile` finds cargo and node itself):

```sh
make test-affected              # cargo tests for what changed vs origin/main
make check-rca                  # one app's full gate, exactly as CI
make e2e-tandem                 # one frontend's Playwright suite
cargo test -p beagle some_name  # narrower: one crate, filtered by name
```

`node scripts/ci/affected.mjs <workspace> --base origin/main` shows what
selection would pick without running anything. [[TESTING]] §8 has the full
list of narrower commands.

## Related

- [[Coding Standards Overview]] — the lint and format side of the gate.
- [[CI Pipeline]] — the jobs that run all this.
- [[Known CI Flakes]] — failures that aren't your change.
- [[Pull Request Flow]] — where testing fits before merge.
