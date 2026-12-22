---
title: Change Detection
tags: [devops, ci]
created: 2026-12-17
updated: 2026-12-17
---

# Change Detection

CI does not run every gate for every change. Two layers of selection keep
runs short and keep scarce macOS runners free. This note explains both, so
you can predict which jobs a diff will run. Hub: [[DevOps]]. Home:
[[Home]].

Release has its own, separate path rules (which app a merge releases).
Those are in [[Versioning and Release Labels#What releases an app]]. The two
lists overlap but are not the same.

## The layers

```
 diff
  |
  v
 [1] docs-only?  (scripts/ci/docs-only.mjs)
  |   yes --> no app gate runs; standards + gate still run
  |   no
  v
 [2] path filter (dorny/paths-filter in ci.yml `changes`)
  |   sets utils / tandem / rca / agent / beagle / ios flags
  v
 [3] inside the root Rust gate, PRs only (scripts/ci/affected.mjs)
      test only the cargo packages the diff reaches, plus their dependents
```

## 1. Docs-only skip

`scripts/ci/docs-only.mjs` decides whether **every** changed path is prose
documentation. If so, the path filter is skipped, every app flag is empty,
and only `standards` and `gate` run.

A path counts as docs when it is a `.md` file and either:

- its file name is `README.md`, `AGENTS.md`, `CLAUDE.md`, `CHANGELOG.md` or
  `CONTRIBUTING.md`, or
- it sits in the repo's `docs/` or a tool's own `docs/` folder.

Markdown that is **not** docs (it runs gates as usual):

- anything inside a frontend package (its `prettier --check` formats
  markdown too);
- markdown compiled into a binary with `include_str!`, such as `skills/`,
  `scout/tui/skills/`, `recap/tui/docs/`, `standup/tui/docs/`, `digest/tui/docs/`.

The rule list is deliberately narrow; anything not listed is treated as
code. On a push to `main` the diff base is the push's `before`; on a PR it
is `origin/<base branch>`.

## 2. The path filter

The `changes` job maps paths to app flags. Each gate job runs only when
its flag is set.

| Flag | Selected by | Gates it runs |
| --- | --- | --- |
| (shared) | `ci.yml`, `_rust.yml`, `_frontend.yml`, `scripts/**`, `standards/**`, root `Cargo.toml` / `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `.nvmrc`, `.prettierrc.json`, the Rust `utils/` crates | every flag below except `ios` |
| `utils` | shared only | `rust` |
| `tandem` | shared, `tandem/**` | `rust`, tandem shell + frontend |
| `rca` | shared, `rca/**`, `skills/**`, `.claude/skills/**` | `rust`, rca shell, desktop, web, web image |
| `agent` | shared, `agent/**` | `rust`, Agentdesk shell + frontend |
| `beagle` | shared, `beagle/**`, the tools living only in `beagle` (`scout/tui`, `recap`, `standup`, `digest`, `server-mode`, `sandbox`, `crew`) and every crate `beagle` links from other apps | `rust` |
| `ios` | `ios/**`, `utils/swift/**`, `scripts/ci/ios.sh`, `standards/swift/**`, `scripts/ci/swift-coverage.mjs` | `ios` (macOS runner) |

The exact lists are in the `filters:` block of `.github/workflows/ci.yml`.

Two design choices worth knowing:

- **Shared tooling re-runs every Rust and frontend gate.** A change to
  `scripts/` or the toolchain could break any app.
- **`ios` is kept narrow on purpose.** It runs on a macOS runner, which is
  scarce. Shared tooling does not select it; only its own files and its own
  gate's script and config do.

The `beagle` flag's list of linked crates must match what `beagle`
actually links. `scripts/release/linked.test.mjs` reads the `Cargo.toml`
files and fails when a linked crate is missing from the list.

## 3. Inside a Rust gate

Within the root cargo workspace, a pull request does not test every
package. `scripts/ci/rust.sh` calls `scripts/ci/affected.mjs` with
`AFFECTED_BASE=origin/<base>`:

```
 changed files --> owning package (deepest dir that contains the file,
                   plus any package that include_str!s it)
               --> reverse-dependency closure (everything that depends on it)
               --> cargo test -p <each affected package>
```

The whole workspace is tested instead when the diff touches a global
trigger: `utils/`, `rust-toolchain.toml`, `scripts/`, `standards/`,
`ci.yml`, `_rust.yml`, or the workspace's own `Cargo.toml`, `Cargo.lock`
or `.cargo/`. The rules live in `scripts/ci/affected-lib.mjs` and are tested
by `affected.test.mjs`.

Pushes to `main` always test the whole workspace, so anything a PR's
selection missed is caught right after merge. Locally, `make test-affected`
runs the same selection. See [[TESTING]] for single-test commands.

## Quick predictions

| You changed | Jobs that run |
| --- | --- |
| Only `docs/**/*.md` or a `README.md` | `changes`, `standards`, `gate` |
| `tandem/tui/src/...` | `rust`, tandem gates, and `beagle` (tandem/tui is linked into `beagle`) |
| `scripts/ci/rust.sh` | every Rust and frontend gate, not `ios` |
| `ios/Beagle/...` | `ios` only (plus `standards`, `gate`) |
| `utils/swift/...` | `ios` only |
| `crew/tui/...` | `rust` (through the `beagle` flag) |

## Related

- [[CI Pipeline]]: the jobs these flags turn on.
- [[Versioning and Release Labels]]: the release path rules.
- [[Testing Overview]], [[TESTING]].
- [[Workspace and Crates]]: the cargo layout the selection walks.
