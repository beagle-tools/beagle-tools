# sandboxed/issue-fix

Fixes one GitHub issue in a draft PR, with the code-changing work done
inside `beagle sandbox` instead of as Claude on this Mac. A host step reads
the issue (with this Mac's `gh`), and the sandboxed step gets it as a file:
the box has its own GitHub login, a proxy allowlist and no tracker tokens.

`acme/widgets` is a placeholder. Pass `-p repo=<owner/name>` for a repo
the sandbox's GitHub login (or App) can push to, or change the default in
both manifests.

## How it starts

- No schedule. `beagle agent -j issue-fix -p issue=12`
  (or `-p repo=your-user/your-repo,issue=12`).

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `issue-fix` (host) | script `scripts/issue-fix.sh`, 5m | `repo`, `issue` params; `gh issue view` | `context.md` (the issue's title, URL and body); `notify.txt` when it stops | `issue-fix-sandbox` with the same params, `--parent` this run |
| `issue-fix-sandbox` | sandbox (`plan:` + `prompts/issue-fix.md`), 90m | `context.md` from the parent, inlined into the plan | `plan.md`, `result.md`, `notify.txt` in its data dir; `sandbox` links the sandbox run folder; one draft PR | — |

## Where things live

- Manifests: `issue-fix.yaml`, `issue-fix-sandbox.yaml`; script
  `scripts/issue-fix.sh`; prompt `prompts/issue-fix.md`.
- Run data: `~/.local/state/agentd/data/<run-id>/`; the sandbox run's own
  folder (checkpoint, logs) through the step's `sandbox` link.

## Known failure modes

- `repo must be owner/name` / `issue must be an issue number` → a bad
  param; fix the caller. **Auto-fixable** when a skill passes the wrong
  shape.
- `could not read <repo>#<n>` → `gh` is not logged in, or can't see the
  repo. **Human-only** (`gh auth login`).
- `ERROR sandbox: stopped blocked_auth` → the sandbox's login can't
  reach the repo. **Human-only** (`beagle sandbox auth status`).
- `ERROR sandbox: stopped agent_blocked` → the issue needs a decision.
  Answer it in `plan.context`, then `beagle agent resume <run>`.
- `ERROR sandbox: stopped budget` → raise `plan.budget` (and
  `timeout_minutes`), then resume.

## Rules a repair must keep

- The sandboxed step changes code only inside the sandbox; never turn it
  into a `claude` step on the host.
- Tracker data reaches the box only as `inputs:` files the host step
  writes; the box gets no tracker tokens.
- One repo per run, one draft PR; nothing merges.

## Verify a fix

- `sh -n scripts/issue-fix.sh`;
  `cargo test -p agent-core --test sandboxed_example`.
- `beagle agent apply`, then `beagle agent -j issue-fix -p repo=<a repo
  the sandbox can push to>,issue=<n>`.
