# pr-review/pr-review

Reviews the pull request you name, loads the review into Tandem's terminal
review queue (`beagle tandem`, the review TUI and the phone through
`beagle serve`), and approves it on GitHub when it is safe to merge.

The Tandem review ends on exactly one of three outcomes:

- **LGTM**: verdict `mergeable`, no comment above `info`. Filed straight
  as done with a short "LGTM" push; nothing waits for you.
- **Mergeable with comments**: `mergeable-with-suggestions` or
  `mergeable-with-unknowns`, with `suggestion`/`issue` comments. Lands in
  your to-review list with a "review ready" push.
- **Unmergeable**: `not-mergeable` with at least one `blocker`. Same as
  above.

On GitHub (the reviewer's `decision.json`, posted by `pr-approve`):

| The review finds | GitHub |
|---|---|
| nothing to fix | approve: "LGTM" |
| open comments it agrees with, still safe | approve with notes: "Approved, but please address: <comment> (from @who)" |
| a comment it disagrees with, or something that must change | nothing; it is in Tandem |
| a failing check that does not matter / one that does | approve, naming it in a note / nothing |
| a small unrelated conflict, or a stacked base not merged yet | approve with a note ("Merge after #192") |
| risky areas (IAM, secrets, prod infra, migrations, data deletion) | nothing, never; Tandem gets a short summary |
| your own PR | nothing (GitHub forbids it); the review is in Tandem |

Resolved and outdated review threads are ignored. The gate skips a PR
entirely (no review) when it is a draft, merged or closed, a person (not a
bot) has an open "changes requested", or you already approved its head
commit. Approvals are pinned to the reviewed commit and never posted twice.

## How it starts

- No schedule. `beagle agent -j pr-review/pr-review -p pr=https://github.com/acme/widgets/pull/12`
  (or `-p pr=acme/widgets#12`): queue that PR, review it, approve it when
  safe.
- Add `dry_run=true` (`-p pr=acme/widgets#12,dry_run=true`) to decide
  everything but post nothing: `pr-approve` writes `would-post.json` in its
  data dir instead. The default is `dry_run=false`: approvals are posted.
- `beagle agent -j pr-review/pr-review`: drain whatever is already queued.
- Tandem can start it after `a` in the TUI or `beagle tandem add`: set
  `kick = ["beagle", "agent", "run", "pr-review/pr-review"]` in
  `~/.config/beagle/tandem.toml`. The gate itself queues with `--no-kick`,
  so a named PR never starts a second reviewer.

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `pr-review` (gate) | script `scripts/pr-review-gate.sh`, 5m | `pr`, `dry_run`; `scripts/pr-facts.sh` (one read-only GraphQL query: threads, bots, CI, mergeability, base, reviews); `beagle tandem add --no-kick`; `beagle tandem claim` (oldest first, until it claims `pr`; at most 10); the review guides | per claim `review-<n>/`: `context.md`, `facts.json`, `facts.md`, `files.txt`, `guides/`; `notify.txt` when it skips or stops | one `pr-reviewer` per kept PR, with params `run`, `context`, `facts`, `pr`, `dry_run` |
| `pr-reviewer` | claude (`prompts/pr-reviewer.md`), 30m, two at a time, read-only | `context`, `facts` and the guides it lists | `review.jsonl` (loaded with `beagle tandem ingest`), `decision.json`; or `beagle tandem fail` | `pr-approve` with `pr`, `dry_run` |
| `pr-approve` | script `scripts/pr-approve.sh`, 5m, `allow_github_writes: true` | the parent's `decision.json`; fresh facts | `now/` (facts), an APPROVE review on GitHub (`posted.json`), or `would-post.json` under dry_run | — |

`decision.json`:
`{"action":"approve"|"approve_with_notes"|"tandem","pr":"owner/repo#n","head_sha":"<40 hex>","notes":["..."],"summary":"...","risky":false,"ci":"...","conflicts":"..."}`.
Before posting, `pr-approve` re-checks: still open and not a draft, head
still `head_sha`, no person's open "changes requested", not your own PR,
not `risky`, every failing check named in `ci` or a note, and no approval
of yours on `head_sha` yet. It posts
`gh api repos/<o>/<r>/pulls/<n>/reviews -f event=APPROVE -f commit_id=<head_sha> -f body=<LGTM or the notes>`.

## Review guides

Your own knowledge about repos and kinds of change, kept outside the
example: `*.md` files in `$PR_REVIEW_GUIDES`, default
`~/.config/beagle/pr-review/guides/` (`examples install` never touches
it). Each starts with TOML (`+++`) or YAML (`---`) frontmatter:

```toml
+++
repos = ["acme/infra", "acme/*"]          # globs on owner/repo; omit = any
files = ["**/*.tf", ".github/workflows/**"]  # globs on changed paths; omit = any
+++
```

A guide applies when the repo matches `repos` and a changed file matches
`files`. The gate copies the matching ones into `review-<n>/guides/` and
lists them at the end of `facts.md`; the reviewer reads them before it
reviews. Sample: `guides/terraform.sample.md`. Set `PR_REVIEW_GUIDES`
under the gate's `env:` to use another dir.

## Where things live

- Manifests: `pr-review.yaml`, `pr-reviewer.yaml`, `pr-approve.yaml`;
  scripts `scripts/pr-review-gate.sh`, `pr-facts.sh`, `pr-guides.sh`,
  `pr-approve.sh`, `scripts/lib/*.jq` (the gates and facts.md); prompt
  `prompts/pr-reviewer.md` (outcomes, severities, the GitHub decision).
- The queue and reviews: the review TUI's store (`beagle tandem paths`);
  `beagle tandem list` shows each PR's stage.
- Run data: `~/.local/state/agentd/data/<run-id>/` (kept a week).

## Known failure modes

- `pr must be a PR URL or owner/repo#n` → a bad param; fix the caller.
  **Auto-fixable** when a skill or step passes the wrong shape.
- `beagle`, `gh` or `jq is not on PATH` → **Human-only**: install it
  where agentd runs.
- `could not read <pr> from GitHub` / `could not fetch <pr>` → `gh` is not
  logged in or cannot read the repo. **Human-only** (`gh auth login`).
- `skipping <pr>: <why>` (gate) or `skipped: <why>` in Tandem → working
  as intended (draft, closed, changes requested, already approved).
- `claimed 10 older queued PRs before reaching <pr>` → the queue was
  backed up; run the job again. Nothing to fix.
- `<pr> was claimed by another reviewer` → a kick or scheduled drain took
  it first; that reviewer handles it. Nothing to fix.
- `ingest` keeps refusing the review → **Auto-fixable** in
  `prompts/pr-reviewer.md`.
- `the reviewer wrote no decision.json` / a bad `decision.json` →
  **Auto-fixable** in the prompt's decision section.
- `pr-approve: ...; not approving` → working as intended; the reason says
  which re-check held it.
- `GitHub refused the approval` → read `posted.json`; usually your own PR
  or missing rights on the repo. **Human-only**.

## Rules a repair must keep

- Only `pr-approve` writes to GitHub (`allow_github_writes: true` on that
  step alone, a script, never a model). The reviewer stays read-only: no
  `gh`, no `allow_github_writes`; its only command besides `beagle tandem`
  is starting `pr-approve`.
- `pr-approve` always re-checks the gates from fresh facts, pins
  `commit_id` to the reviewed head, never approves `risky` or your own PR,
  and posts nothing when you already approved that commit.
- The gate queues with `--no-kick` and starts steps with
  `${AGENTD_CTL:-beagle agent} run`, never a hard-coded control command.
- The outcome rules (`not-mergeable` ⇔ a `blocker`; LGTM = `mergeable`
  with nothing above `info`) are enforced by `ingest` in
  `tandem/lib/queue`; change them there and in the prompt together.

## Verify a fix

- `sh -n scripts/*.sh`; `cargo test -p agent-core --test pr_review_example
  --test pr_review_gates --test pr_review_approve`.
- `beagle agent -j pr-review/pr-review -p pr=<a PR you can read>,dry_run=true`,
  then `beagle tandem list` (the PR is `done` or `ready`) and the
  `pr-approve` run's `would-post.json` or its "not approving" line.
