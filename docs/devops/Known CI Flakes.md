---
title: Known CI Flakes
tags: [devops, ci, troubleshooting]
created: 2026-12-17
updated: 2026-12-17
---

# Known CI Flakes

Some red runs are not caused by your change. This note lists the ones seen
in this repo, how to recognize each, and what to do. It exists so an agent
does not "fix" code that was never broken, and does not ignore a failure
that is real. Hub: [[DevOps]]. Home: [[Home]].

**Rule zero:** a flake is a claim you must check. Re-run once. If it fails
the same way twice, treat it as real.

## Quick table

| Symptom | Where | Real? | Do |
| --- | --- | --- | --- |
| `gate` red, some job `cancelled` | any PR or `main` | No, if a newer push exists | Look at the newest run only. |
| Many `ci` runs on `main` cancelled | `main` | No | Expected during merge bursts. |
| Many `release` runs cancelled with no jobs | `release` | No | Replaced in the queue; see [[Release Pipeline#Concurrency: one run at a time]]. |
| macOS release job cancelled, no runner, no steps | `release` | No | See [[Release Retry and Runner Capacity]]. |
| Long queue, annotation about macOS arm64 capacity | `release`, `ios` | No | Wait. |
| `Text file busy (os error 26)` in a Rust test | `rust (.)` | Should not happen now | Retried inside `beagle_utils::process`; a repeat is a child spawned some other way. |
| iOS UI test fails once then passes | `ios` | No | Already retried once by the script. |
| A PR shows no checks at all | PR | - | It conflicts with `main`; rebase. |
| `standards` fails on commit emails | `standards` | Yes | Fix `user.email`, rewrite the commits. |
| Node 20 deprecation annotations | any | No | Informational only. |

## Details

### Cancelled means red

`gate` fails on `cancelled` as well as `failure` (see [[CI Pipeline]]).
`ci` uses `cancel-in-progress` per ref, so every newer push cancels the
older run. The older commit's red `gate` means nothing once a newer run
exists. On a PR, only the head commit's checks count.

### ETXTBSY: "Text file busy"

Some Rust tests write a fake executable (for example a stand-in for an
agent CLI) into a temp dir and run it at once. On Linux, if another thread
still holds the file open for writing when `exec` happens, the kernel
returns `ETXTBSY`. The test then fails with a message like
`<tmp>/claude --version failed: Text file busy (os error 26)`. It has been
seen in the crew tests in the root workspace on a push to `main` whose PR
was green.

Fixed 2026-12-21: every bounded spawn in `beagle_utils::process`
(`output_with_timeout`, `output_with_input_and_timeout`,
`status_with_timeout`, `spawn_bounded`) retries `ETXTBSY` five times over
about 150 ms (`utils/src/process/busy.rs`, with a Linux test that holds a
binary open for writing). `gh`, `beagle serve`'s features switch and crew's
`claude --version` probes all go through it. If the error comes back, find
the child spawned some other way (a bare `Command::output` or `spawn`) and
route it through `beagle_utils::process`, rather than re-running.

### iOS simulator and UI tests

UI tests launch the app through the simulator's launch services, which
flake on CI runners independent of the code. `scripts/ci/ios.sh` retries a
failing UI test once; a test that fails twice fails the gate. Unit tests
never retry. Tests run on one simulator with no parallel clones because
clones were a frequent source of launch failures. See [[iOS App Builds]].

### No checks on a PR

GitHub runs PR workflows on a test merge with the base branch. A PR that
conflicts with `main` has no test merge, so CI never starts and the PR
shows no checks, not failed ones. Check
`gh pr view <N> --json mergeStateStatus` and rebase. See [[Merge Flow]].

### Commit emails

The `standards` job fails when any commit since `origin/main` is not
authored and committed with a GitHub noreply address. This is real and
will not pass on re-run. It is common for agents working in a fresh
checkout or worktree whose `user.email` was never set. See
[[Working in a Worktree]].

### Affiliation guard on forks

Fork PRs get no secrets, so the affiliation guard is skipped there, not
failed. It runs again on the push to `main`; run `make standards` locally
before merging a fork PR.

## Not flakes

- clippy or rustdoc warnings: all are errors by design.
- A file over 400 lines: split it; never raise the limit.
- `--locked` failures: commit the `Cargo.lock` change.
- A release build failure that is not a runner shortage: fix forward.

## Related

- [[CI Pipeline]], [[Change Detection]], [[Release Retry and Runner Capacity]].
- [[Testing Overview]], [[TESTING]].
