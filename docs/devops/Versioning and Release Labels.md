---
title: Versioning and Release Labels
tags: [devops, release, versioning]
created: 2026-12-17
updated: 2026-12-17
---

# Versioning and Release Labels

Each releasable app carries its own semantic version and its own tags.
Nobody edits a version number by hand: the release planner computes it from
the last published release and the labels of the PRs merged since. This
note explains how. Hub: [[DevOps]]. Home: [[Home]].

The full contract is in [[RELEASING]] ("What triggers a release",
"Versions"). The rules are code in `scripts/release/lib.mjs`, tested by
`scripts/release/plan.test.mjs` and `published.test.mjs`.

## Tags

```
beagle-<app>-vX.Y.Z      one per release, e.g. beagle-cli-v1.4.2
beagle-<app>-latest      a rolling "mirror" release, assets replaced each time
```

`<app>` is one of `cli`, `rca`, `workflows`, `tandem` (see
[[Delivery Flow#What "an app" means here]]). No app owns GitHub's
repo-wide "latest" release; every release is published with
`make_latest=false`.

## Labels

| PR label | Bump | Example |
| --- | --- | --- |
| `release:major` | major | 1.4.2 -> 2.0.0 |
| `release:minor` | minor | 1.4.2 -> 1.5.0 |
| `release:patch` or none | patch | 1.4.2 -> 1.4.3 |

- The planner collects the labels of **every PR merged since the app's
  last published release** (first-parent commits, up to 50) and the highest
  one wins. So one `release:minor` PR in a batch of patches gives a minor.
- One label applies to every app that PR releases.
- The label is read at release time. Relabeling after the merge does
  nothing for that release.
- Labels are created by `scripts/github/labels.sh` (idempotent).

## What releases an app

The planner diffs each app **from its last published release tag** to the
commit being released. An app releases when any changed path is
"release-relevant" to it.

```
 for each app:
   base = highest beagle-<app>-v* tag whose GitHub release is published
   paths = git diff --name-only base..HEAD
   release if any path is release-relevant (rules below)
   never published at all? -> always release
```

Release-relevant, in the order `isReleaseRelevant` checks:

1. `utils/swift/**` releases nothing (BeagleKit is Swift, for the phone).
2. The app's own Homebrew formula or cask in `packaging/homebrew/`
   releases it, so packaging edits reach the tap.
3. Markdown the app embeds with `include_str!` releases it (the rca skills;
   for `cli` also recap, standup, digest and scout docs/skills and
   `agent/examples/`).
4. Any other `*.md` releases nothing.
5. Root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` and `utils/**`
   release **every** app.
6. For `cli`: every crate `beagle` links from other folders
   (`LINKED_PREFIXES`), so a change in `rca/tui/` releases both `rca` and
   `cli`.
7. The app's own folder, minus its `docs/` subfolder.

CI configuration and `scripts/` release nothing by themselves.

> Note: the path table in [[RELEASING]] lists the `cli` paths by hand and
> may lag `LINKED_PREFIXES` in `scripts/release/lib.mjs` (for example the
> `server-mode/`, `sandbox/` and `crew/` folders). The code is the source of
> truth.

## How the version is chosen

`planApp` in `scripts/release/lib.mjs` decides per app, in this order:

| # | Situation | Result |
| --- | --- | --- |
| 1 | The commit already carries a `beagle-<app>-v*` tag | Release that version as-is (re-runs, manual re-release). |
| 2 | Nothing release-relevant changed | Skip. |
| 3 | `main` has moved past this commit | Skip; the newer run releases these changes too. |
| 4 | Unpublished tags exist above the last published version | Delete them and their drafts, and reuse the number. |
| 5 | No published release yet | Use the version in the app's version file. |
| 6 | Otherwise | Bump the last published version by the labels. |

Rule 4 is why version numbers never skip: a draft left behind by a
cancelled run is replaced, not bumped past. Rule 3 is the "stale main"
check that keeps a run that waited in the queue from releasing an old
commit. See [[Release Retry and Runner Capacity]] for how these interact
with retries.

## Version files are never bumped in git

The version files (`beagle/Cargo.toml`, `rca/tui/Cargo.toml`,
`agent/tui/Cargo.toml`, `tandem/desktop/src-tauri/tauri.conf.json`) only
matter for an app's very first release. After that, release CI runs
`node scripts/set-version.mjs <X.Y.Z>` in the app folder to stamp every
version location (Cargo manifests, the lockfile, `package.json`,
`tauri.conf.json`) on the runner. The result is never committed. So
`beagle --version` always reports the tag it was built from, while the
version in git can look old. That is expected.

## Checking a plan locally

```sh
node scripts/release/plan.mjs --dry-run --after <sha> [--labels release:minor]
```

`--dry-run` pushes and deletes nothing and skips the stale-main check.

## Local tags can lie

Because the planner deletes and re-creates tags with reused numbers, a
clone's local tags can point at old commits. `git fetch --tags` does not
move an existing local tag. Use `git fetch --tags --force`, or ask the
remote directly with `git ls-remote origin 'refs/tags/beagle-*'`. Never
push tags from a clone with stale tags.

## Related

- [[Release Pipeline]]: what happens after the plan.
- [[Merge Flow]]: set the label before merging.
- [[SDLC]]: who sets labels.
