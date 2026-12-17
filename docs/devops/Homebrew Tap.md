---
title: Homebrew Tap
tags: [devops, release, homebrew]
created: 2026-12-17
updated: 2026-12-17
---

# Homebrew Tap

Homebrew is the main way users install beagle tools on a Mac. The tap is a
separate public repository, `beagle-tools/homebrew-tap`, that release CI
writes to. This note explains what it gets and where to edit it. Hub:
[[DevOps]]. Home: [[Home]].

**Rule: edit `packaging/homebrew/` in this repo, never the tap.** The next
release overwrites the tap copy.

## What lives where

```
 this repo: packaging/homebrew/
   Formula/beagle.rb.tmpl            --render-->  tap: Formula/beagle.rb
   Formula/beagle-rca.rb.tmpl        --render-->  tap: Formula/beagle-rca.rb
   Formula/beagle-workflows.rb.tmpl  --render-->  tap: Formula/beagle-workflows.rb
   Casks/beagle-tandem.rb            --copy---->  tap: Casks/beagle-tandem.rb
   Casks/beagle-rca-desktop.rb       --copy---->  tap: Casks/beagle-rca-desktop.rb
   Casks/beagle-agentdesk.rb         --copy---->  tap: Casks/beagle-agentdesk.rb
```

| Tap entry | Kind | App | Installs |
| --- | --- | --- | --- |
| `beagle` | formula | `cli` | the unified `beagle` (and deprecated `beagle-agentd`) |
| `beagle-rca` | formula, deprecated | `rca` | the standalone rca `beagle` + `beagle-agentd` |
| `beagle-workflows` | formula, deprecated | `workflows` | `agentd`, `agentctl`, `agenttop` |
| `beagle-tandem` | cask | `tandem` | `Tandem.app`, and links its `tandem-cli` onto PATH |
| `beagle-rca-desktop` | cask | `rca` | `Beagle.app` |
| `beagle-agentdesk` | cask | `workflows` | `Agentdesk.app` |

The per-app names are in `scripts/release/apps.sh` (`APP_FORMULA`,
`APP_CASKS`, `APP_ASSET`). Note the `cli` app's formula is `beagle` while
its tarballs are named `beagle-cli-*`.

## Formulas are versioned

A formula template holds `@VERSION@` and one `@SHA_<TARGET>@` per target.
`scripts/release/homebrew.sh` fills them from the release's `.sha256`
assets and refuses to write a file with placeholders left. Each formula
points at the **versioned** release's tarballs, so `brew` verifies exactly
what CI built.

The `beagle` formula also:

- declares `conflicts_with "beagle-rca"` (both install a `beagle`);
- prints caveats: run `beagle setup` once, and re-run the agent service
  installs once if they were set up with the old standalone binaries;
- runs a test that `beagle --version` reports the formula version.

## Casks are static

Casks use `version :latest` and `sha256 :no_check` and point at the
rolling `beagle-<app>-latest` mirror. They never need a version bump. After
the first install, each desktop app updates itself from its in-app button
(see [[Install and Update#Desktop apps]]).

Because the desktop apps are not notarized, each cask clears the
quarantine attribute after install so the first launch works.

## When the tap gets updated

Only when **that app releases**. A change to a formula or cask therefore
must release its app, or it would never reach the tap. `PACKAGING_FILES`
in `scripts/release/lib.mjs` makes each packaging file release-relevant to
its app, and a test fails for a file that no app owns.

```
 app publishes --> homebrew job
                     |  pick auth: deploy key (preferred) / token / none
                     |  none --> warning, skip (release still done)
                     v
                   render + copy --> git commit "beagle-<app> X.Y.Z"
                     |
                     v
                   push; rejected? --> rebase, retry (up to 5 times)
```

Release CI never deletes files in the tap. Retiring a formula (the
deprecated ones are scheduled for removal) means removing its template,
its `PACKAGING_FILES` entry and its `APP_FORMULA`, then deleting the tap
file by hand. The steps are in [[RELEASING]] ("Homebrew").

## Rendering locally

The header of `scripts/release/homebrew.sh` has a recipe with fake
checksums that renders into a scratch directory without touching GitHub.

## Related

- [[Release Pipeline]]: the publish job that runs this.
- [[Install and Update]]: what users type.
- [[Secrets and Signing]]: the tap deploy key and token secrets.
