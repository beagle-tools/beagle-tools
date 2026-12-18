+++
# A sample review guide. Copy it into your guides dir
# (~/.config/beagle/pr-review/guides/, or $PR_REVIEW_GUIDES) as
# terraform.md and make it yours; `beagle agent examples install` never
# touches that dir. The reviewer gets this guide when the PR's repo matches
# one of `repos` and one changed file matches one of `files`. Leave a key
# out to match anything; e.g. repos = ["acme/infra", "acme/*-terraform"].
files = ["**/*.tf", "**/*.tfvars", "**/.terraform.lock.hcl"]
+++

# Reviewing Terraform changes

The diff shows what the code says; the plan shows what will happen. Review
both.

## Read the plan, not only the diff

- Find the plan output: a bot comment on the PR or a CI check's summary.
  No plan for a changed root module means you cannot know the effect:
  say so (`tandem`), don't guess.
- A plan older than the head commit is stale; treat it as missing.

## Classify every destroy and replace

- List each resource the plan will destroy or replace (`-/+`, `+/-`).
- Expected (the PR says it renames or removes that thing) is fine; name
  it in a note.
- Unexpected, or anything holding data (databases, buckets, volumes,
  queues, DNS zones, keys): never approve. Send it to Tandem with the
  resource addresses.
- A `moved` or `import` block should make a rename show as a move, not a
  destroy plus create. Check it does.

## Watch for drift

- Changes in the plan that the diff does not explain are drift: someone
  changed the real infrastructure by hand. Name them and send the PR to
  Tandem; applying would silently undo that change.

## Always risky

- IAM policies and roles, security groups and network rules opened to the
  world, secrets and keys, state backend or provider version changes:
  Tandem with a short summary, never an automatic approval.
