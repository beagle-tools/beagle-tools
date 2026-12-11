# pr-review/pr-review

Reviews the pull request you name and ends on exactly one of three
outcomes, loaded into Tandem's terminal review queue (`beagle tandem`, the
review TUI and the phone through `beagle serve`):

- **LGTM**: verdict `mergeable`, no comment above `info`. Filed straight
  as done with a short "LGTM" push; nothing waits for you.
- **Mergeable with comments**: `mergeable-with-suggestions` or
  `mergeable-with-unknowns`, with `suggestion`/`issue` comments. Lands in
  your to-review list with a "review ready" push.
- **Unmergeable**: `not-mergeable` with at least one `blocker`. Same as
  above.

Nothing is posted to GitHub; you post the comments you agree with from the
TUI.

## How it starts

- No schedule. `beagle agent -j pr-review -p pr=https://github.com/acme/widgets/pull/12`
  (or `-p pr=acme/widgets#12`): queue that PR and review it.
- `beagle agent -j pr-review`: drain whatever is already queued.
- Tandem can start it after `a` in the TUI or `beagle tandem add`: set
  `kick = ["beagle", "agent", "run", "pr-review/pr-review"]` in
  `~/.config/beagle/tandem.toml`. The gate itself queues with `--no-kick`,
  so a named PR never starts a second reviewer.

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `pr-review` (gate) | script `scripts/pr-review-gate.sh`, 5m | `pr` param; `beagle tandem add --no-kick`; `beagle tandem claim` (oldest first, until it claims `pr`; at most 10) | `review-<n>/context.md` and `claim-<n>.err` per claim; `notify.txt` when it stops | one `pr-reviewer` per claimed PR, with params `run` and `context` |
| `pr-reviewer` | claude (`prompts/pr-reviewer.md`), 30m, two at a time | the `context` file | `review.jsonl` in its data dir, loaded with `beagle tandem ingest`; or `beagle tandem fail` | — |

## Where things live

- Manifests: `pr-review.yaml`, `pr-reviewer.yaml`; gate
  `scripts/pr-review-gate.sh`; prompt `prompts/pr-reviewer.md` (the
  outcome table and severity rules).
- The queue and reviews: the review TUI's store (`beagle tandem paths`);
  `beagle tandem list` shows each PR's stage.
- Run data: `~/.local/state/agentd/data/<run-id>/` (kept a week).

## Known failure modes

- `pr must be a PR URL or owner/repo#n` → a bad param; fix the caller.
  **Auto-fixable** when a skill or step passes the wrong shape.
- `beagle is not on PATH` → **Human-only**: install beagle where agentd
  runs.
- `could not fetch <pr>` / `beagle tandem claim failed` with a GitHub auth
  error → `gh` is not logged in or cannot read the repo. **Human-only**
  (`gh auth login`).
- `claimed 10 older queued PRs before reaching <pr>` → the queue was
  backed up; run the job again. Nothing to fix.
- `<pr> was claimed by another reviewer` → a kick or scheduled drain took
  it first; that reviewer handles it. Nothing to fix.
- `ingest` keeps refusing the review (a verdict that contradicts the
  severities, bad lines) → **Auto-fixable** in `prompts/pr-reviewer.md`.

## Rules a repair must keep

- Read-only on GitHub: no `allow_github_writes`, no `gh` in the reviewer,
  never comment, approve, merge or push.
- The gate queues with `--no-kick` and starts steps with
  `${AGENTD_CTL:-beagle agent} run`, never a hard-coded control command.
- The outcome rules (`not-mergeable` ⇔ a `blocker`; LGTM = `mergeable`
  with nothing above `info`) are enforced by `ingest` in
  `tandem/lib/queue`; change them there and in the prompt together.

## Verify a fix

- `sh -n scripts/pr-review-gate.sh`;
  `cargo test -p agent-core --test pr_review_example`.
- `beagle agent -j pr-review -p pr=<a PR you can read>`, then
  `beagle tandem list`: the PR is `done` (LGTM) or `ready`.
