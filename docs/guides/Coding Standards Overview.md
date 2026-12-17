---
title: Coding Standards Overview
tags: [guides, standards]
created: 2026-12-17
updated: 2026-12-17
---

# Coding Standards Overview

beagle-tools has **one set of coding standards for every app**:
[[CODING_STANDARDS]] (`docs/CODING_STANDARDS.md`). This note is a map of it,
plus what `make standards` actually checks. Read the full doc before you
change code; it is the source of truth.

Part of [[Guides]]. Back to [[Home]].

## The contract

If the CI `gate` job (or `make check` locally) is green, the change can be
merged. There are no optional and no warnings-only checks. That only works
because the gate is strict, so **nothing is ever weakened to get green**:
fix the code or split the file. App `AGENTS.md` files add domain rules but
never loosen a standard. See [[CI Pipeline]].

## What the standards doc covers

| Section | The gist |
|---|---|
| 1. General | 400-line limit, one job per file, comments say *why*, zero warnings, errors reach the user, degrade don't die, bounded resources, atomic writes, untrusted paths, formats are public API, shared code in `utils/`, one config/store layout, one folder per tool |
| 2. Rust | Shared lints (`unsafe` forbidden; `unwrap`/`expect`/`panic` denied; `missing_docs`), typed errors with `thiserror`, newtypes and enums over strings, parse don't validate, one concurrency model per app, test rules, dependency justification, the TUI keymap and chrome |
| 3. TypeScript / React | Shared `tsconfig` and ESLint base, no `any` or `!`, one IPC module wraps `invoke()`, Rust owns the domain, vitest + Playwright |
| 4. Swift | Same bar as Rust: strict swift-format, shared `Shared.xcconfig`, locked dependencies, coverage floors that only go up |
| 5. Workflow | Branch names, Conventional Commits, small PRs, what/why/how-tested descriptions. See [[Pull Request Flow]] |

## What `make standards` runs

`make standards` is the same as CI's `standards` job. It runs five things,
in this order (see the `standards:` target in `Makefile`):

```text
 make standards
   ├─ scripts/check-file-length.sh     400-line rule
   ├─ scripts/check-affiliation.sh     no employer/client names
   ├─ scripts/check-commit-email.sh    noreply commit emails only
   ├─ node scripts/check-standards.mjs shared-config drift + layout + TUIs + iOS
   └─ node --test scripts/ci/*.test.mjs scripts/release/*.test.mjs ...
                                        the CI and release scripts' own tests
```

### The 400-line rule

`scripts/check-file-length.sh` fails any tracked or not-yet-tracked source
file over 400 lines, blank lines and comments included. It checks Rust,
TypeScript, JavaScript, CSS, Astro, shell and Swift files. A file that wants
to grow past 400 lines should be split by responsibility. For Rust, turn the
module into a directory and re-export from `mod.rs`. The limit is never
raised. ESLint applies the same 400 (`max-lines`) to frontends.

### The affiliation guard

`scripts/check-affiliation.sh` keeps employer and client names out of the
public repo. Its patterns are **never committed** (listing them would be
the leak): CI reads them from a repository secret, locally from an env var
or a file under `~/.config/beagle-tools/`. With no patterns it warns and
passes locally, but CI requires them. It prints only file names, never the
matching text, because CI logs are public. Fork PRs get no secrets and skip
it; the push to `main` re-runs it.

### Commit emails

`scripts/check-commit-email.sh` fails when any commit not yet on
`origin/main`, or the checkout's `user.email`, is not a GitHub noreply
address. Again it prints only a count, never an address.

### Shared-config drift (`check-standards.mjs`)

`scripts/check-standards.mjs` is the big one. It fails when:

| Area | Fails when |
|---|---|
| Rust workspaces | A workspace's `[workspace.lints]` differs from `standards/cargo-lints.toml`; a package doesn't opt in with `[lints] workspace = true`; a package has its own lint table; an unlisted cargo workspace exists; a per-app `rustfmt.toml`, `clippy.toml` or toolchain pin exists |
| Frontends | `packageManager` isn't the same pinned pnpm everywhere; a required script (`format:check`, `lint`, `typecheck`, `test`, `build`, `e2e`) is missing; lint lacks `--max-warnings 0`; `test` isn't vitest or `e2e` isn't Playwright; no `playwright.config.ts` or `pnpm-lock.yaml`; a `package-lock.json` exists; `tsconfig.json` doesn't extend the base or redefines a shared flag; ESLint doesn't build on the base or switches a rule off; a local prettier config changes a shared key |
| Pinned actions | Any `uses:` in `.github/` that points outside the repo is not pinned to a full 40-character commit SHA (the tag goes in a comment). A moved tag must not change what runs with release secrets. See [[Secrets and Signing]] |
| TUI keymap | The keymap table in [[CODING_STANDARDS]], `standards/tui-standards.json` and each TUI disagree, or a TUI binds a GitHub-write capital it hasn't declared (`scripts/ci/tui-standards.mjs`) |
| Layout | A file or crate sits outside the one-folder-per-tool layout of [[LAYOUT]] (`scripts/ci/layout.mjs`) |
| iPhone apps | An Xcode project isn't a known, gated app, has its own Swift format config, or commits a signing identity (`scripts/ci/ios-standards.mjs`) |
| Swift settings | A project overrides `standards/swift/Shared.xcconfig`, a package target skips the shared settings, or dependencies aren't locked (`scripts/ci/swift-standards.mjs`) |

The set of workspaces and frontends is **closed**: adding one means adding
it to `check-standards.mjs`, `.github/workflows/ci.yml` and the root
`Makefile` in the same PR, so nothing ships without a gate.

## What the per-app gates add

`make standards` checks configuration. The app gates check the code:

| Script | Runs |
|---|---|
| `scripts/ci/rust.sh <dir>` | `cargo fmt --check`, clippy `-D warnings`, tests, `cargo doc -D warnings`, all `--locked` |
| `scripts/ci/frontend.sh <dir>` | frozen install, prettier, ESLint, `tsc`, vitest, build, Playwright e2e |
| `scripts/ci/ios.sh <dir>` | swift-format lint, tests on a simulator, coverage floors, DocC, the analyzer |

Run them through `make check-rust`, `make check-<app>` or `make check-ios`.
See [[Testing Overview]] and [[CI Pipeline]].

## Related

- [[Agent Onboarding]] — the rules you must not break.
- [[Workspace and Crates]] — how the cargo workspace is laid out.
- [[Change Detection]] — which gates run for a change.
