---
title: DevOps
tags: [devops, hub]
created: 2026-12-17
updated: 2026-12-17
---

# DevOps

This is the map of how a change travels from a branch to a user's Mac.
Nothing here is manual: a green `gate` check plus a squash-merge to `main`
is the whole release process. Back to [[Home]].

Read [[Delivery Flow]] first. It is the end-to-end picture. The other
notes zoom in on one stage each.

```
 branch --> PR --> CI (gate) --> squash-merge --> release workflow
                                                     |
             +---------------------------------------+
             v
  tag + draft --> build (macOS/Linux/Windows) --> publish --> Homebrew tap
                                                     |
                                                     v
                         user's Mac: brew upgrade / beagle update / in-app update
                                                     |
                                                     v
                         launchd services move onto the new binary
```

## Notes in this area

| Note | What it covers |
| --- | --- |
| [[Delivery Flow]] | The whole path, branch to Mac, in one diagram, with where each stage lives. |
| [[CI Pipeline]] | The `ci` workflow: its jobs, the reusable gates, and the single `gate` check. |
| [[Change Detection]] | Which paths run which CI gates, the docs-only skip, and per-package test selection. |
| [[Merge Flow]] | Required checks, the one-review rule, squash-only merges, and why the owner merges with admin. |
| [[Versioning and Release Labels]] | Per-app semver, `release:*` labels, which paths release which app, version stamping. |
| [[Release Pipeline]] | The `release` workflow: plan, tag, draft, build, publish, mirror, tap. |
| [[Homebrew Tap]] | What the tap gets on each release: rendered formulas and static casks. |
| [[Install and Update]] | Installing on a Mac, `beagle update`, `brew upgrade`, desktop in-app updates. |
| [[Services on Upgrade]] | How `beagle serve`, agentd and the rca agent move onto a new binary. |
| [[Release Retry and Runner Capacity]] | macOS runner shortages, cancelled jobs, the retry workflow and its limits. |
| [[Secrets and Signing]] | Every secret by name, Developer ID signing status, ad-hoc signing effects. |
| [[iOS App Builds]] | How the iPhone app is checked in CI and installed from Xcode. |
| [[Known CI Flakes]] | Failures that are not your change, and how to tell. |

## Existing reference docs

These predate the vault and hold the detailed contracts. The notes above
summarize and link to them rather than repeat them.

- [[RELEASING]]: the release contract (paths, versions, assets, secrets).
- [[SDLC]]: issue to PR to merge to release, labels, who does what.
- [[DEVELOPMENT]]: local setup and `make` targets.
- [[TESTING]]: what tests a change needs and how CI selects them.

## Related areas

- [[Architecture]]: what is being built and shipped ([[The beagle Binary]],
  [[Background Services]], [[Keychain Storage]]).
- [[Tools]]: the tools that ride inside `beagle`.
- [[Guides]]: [[Pull Request Flow]], [[Working in a Worktree]],
  [[Agent Onboarding]].
