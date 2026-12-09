# baseline/worktree-vacuum

Removes git worktrees, and their local branches, once their pull request is
merged or closed, so agent worktrees do not pile up. It removes only what is
safe to lose: the PR has been done for `VACUUM_GRACE_HOURS` (default 24),
the worktree's commit is the PR's head, and nothing is uncommitted.

## How it starts

Hourly (cron, UTC). Manual: `beagle agent -j worktree-vacuum`, or
`-p dry_run=true` to only report. Env: `BASELINE_REPOS` (where to look for
checkouts, default `~/GitHub`), `VACUUM_GRACE_HOURS`.

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `worktree-vacuum` | script (`scripts/worktree-vacuum.sh`) | `git worktree list`, `gh pr list --head <branch>` | removes worktrees and branches, `notify.txt` | — |

## Where things live

- Manifest and scripts: `agent/examples/baseline/worktree-vacuum.yaml`,
  `scripts/worktree-vacuum.sh`, `scripts/lib/repos.sh` (checkout discovery).

## Known failure modes

- Everything kept with "could not ask GitHub" → `gh` is signed out, or the
  account cannot see that repo. **Human-only**: `gh auth status`.
- `worktree remove` fails → the worktree is locked (`git worktree unlock`)
  or a process holds it. **Human-only**.

## Rules a repair must keep

- Never remove a worktree with uncommitted or untracked changes, one whose
  commit is not the PR's head, or one whose PR is open or missing.
- Never use `--force`.
- A failed GitHub lookup keeps the worktree.

## Verify a fix

`sh -n scripts/worktree-vacuum.sh`, `cargo test -p agent-core baseline`,
then `beagle agent -j worktree-vacuum -p dry_run=true`.
