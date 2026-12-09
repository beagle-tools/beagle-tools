# baseline/branch-sweep

Lists your remote branches (last commit by you) that are older than
`SWEEP_MIN_AGE_DAYS` (default 14) and that no open PR uses. It never
deletes anything; the list in `branches.md` is for you to act on.

## How it starts

Mondays at 09:00 local time. Manual: `beagle agent -j branch-sweep`. No
params. Env: `BASELINE_REPOS` (default `~/GitHub`), `SWEEP_MIN_AGE_DAYS`.

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `branch-sweep` | script (`scripts/branch-sweep.sh`) | `git fetch --prune origin`, `git for-each-ref`, `gh pr list --head <branch>` | `branches.md`, `notify.txt` | — |

## Where things live

- Manifest and scripts: `agent/examples/baseline/branch-sweep.yaml`,
  `scripts/branch-sweep.sh`, `scripts/lib/repos.sh` (checkout discovery).
- "Yours" means the commit's author email equals the checkout's
  `user.email`.

## Known failure modes

- A checkout cannot fetch → it is listed from the refs it last saw.
- A branch skipped with "could not ask GitHub" → `gh` cannot see that repo.
  **Human-only**: `gh auth status`.

## Rules a repair must keep

- Report only. Never delete a branch, local or remote.
- Never list the default branch, or a branch with an open PR.

## Verify a fix

`sh -n scripts/branch-sweep.sh`, `cargo test -p agent-core baseline`, then
`beagle agent -j branch-sweep` and read `branches.md` in its data dir.
