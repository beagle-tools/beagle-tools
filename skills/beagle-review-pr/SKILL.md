---
name: beagle-review-pr
description: Hand one pull request to beagle's `pr-review` agent job — check the job is installed, run `beagle agent -j pr-review/pr-review -p pr=<PR>`, print the run id and where to follow it (agent logs, Tandem, the phone), and stop. Takes a PR URL (https://github.com/acme/widgets/pull/12) or `owner/repo#n` (acme/widgets#12). Use when the user says "/beagle-review-pr", "review this PR with beagle", "queue a PR review", "send this PR to beagle", or "have the agent review <PR>". Never reviews the PR itself and never posts to GitHub itself (the job may approve the PR when it is safe to merge).
---

# Queue a PR review

`beagle agent`'s `pr-review` job reviews one pull request unattended,
files the result in Tandem's review queue as one of three outcomes (LGTM,
mergeable with comments, or unmergeable), and approves the PR on GitHub
when it is safe to merge. This skill only starts that job.

**You never review the PR.** Don't read the diff, don't comment on it,
don't post anything to GitHub, don't wait for the run to finish. You start
one run, say where to watch it, and stop.

## 1. Get the PR

The user gives a PR URL (`https://github.com/acme/widgets/pull/12`) or
`owner/repo#n` (`acme/widgets#12`). Pass it through as given. If they gave
neither (just a number, or nothing), ask for the full URL or
`owner/repo#n`; don't guess the repo.

## 2. Check the job is installed

```sh
beagle agent get jobs
```

The list must have a `pr-review/pr-review` row. If it doesn't, stop and
tell the user to install it once:

```sh
beagle agent examples install pr-review && beagle agent apply
```

Don't run that yourself unless the user says to. If `beagle agent` itself
is missing or errors, report the error and stop.

## 3. Start the run

Run exactly this, once:

```sh
beagle agent -j pr-review/pr-review -p pr=<PR>
```

e.g. `beagle agent -j pr-review/pr-review -p pr=acme/widgets#12`. Always
the qualified `pr-review/pr-review`: a bare `pr-review` is ambiguous when
another project also has a `pr-review` job. If the user says not to post
anything ("dry run", "don't approve"), add `,dry_run=true`:
`-p pr=acme/widgets#12,dry_run=true`.

- **Never run `beagle tandem add` first.** The job's gate queues the PR in
  Tandem itself; adding it yourself can start a second review.
- The first line of output is the run id. If the command fails (unknown
  job, bad param, daemon down), show the error and stop; don't retry with
  other commands.

## 4. Tell the user where to follow it

Reply with the run id and these, then stop:

- **The run:** `beagle agent logs <run-id> -f` follows the gate (it queues
  and claims the PR, then starts the reviewer). The review itself is a
  second run: `beagle agent logs pr-review/pr-reviewer -f`, and the
  GitHub approval (or why not) a third: `beagle agent logs pr-review/pr-approve`.
  `beagle agent` opens the dashboard.
- **The result:** `beagle tandem` (the review TUI) or `beagle tandem list`.
  `done` means LGTM, nothing to do; when safe, the PR is approved on GitHub. `ready` means it has comments, or it is
  unmergeable; open it in the TUI and post the comments you agree with.
- **The phone:** the Tandem screens in the Beagle app show the same queue,
  and the review sends a push: "LGTM", or "review ready" when it needs you.

Keep the reply short: the run id, the three lines above, nothing else.
