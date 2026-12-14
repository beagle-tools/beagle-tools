---
name: sandbox-plan
description: Write a complete, checked `beagle sandbox` plan with the user — ask briefly what the sandbox should do, which repo, what done means and whether it needs AWS or a browser, then run `beagle sandbox plan new`, fill every section concretely (runnable Done-when commands where possible), run `beagle sandbox plan check` until it passes, and print the `beagle sandbox run <plan> --detach` command for the user to start. Use when the user says "/sandbox-plan", "write a sandbox plan", "plan a sandbox run", "make the sandbox do X", or wants an agent to work on something unattended in the sandbox. Never starts the run.
---

# Write a sandbox plan

`beagle sandbox run <plan>` hands one plan to a Claude agent in a locked
container and leaves it working until the plan's "Done when" holds. The
plan is the agent's whole brief: nobody is there to answer questions. Your
job is to turn a short conversation into a plan that is concrete enough to
finish unattended and that passes `beagle sandbox plan check`.

**You never start the run.** Not `run`, not `resume`, not with
`--max-rounds 1` "to try it". You end by printing the command; the user
starts it.

The user guide is `sandbox/README.md` in the beagle-tools repo
("Write a plan"); a filled example is `sandbox/examples/plan.md`. Read
them if you are unsure of a rule below.

## 1. Ask, briefly

One short message, only what you can't find out yourself:

1. **What should the sandbox do?** The end state, in a sentence or two.
2. **Which repo, and which base branch?** `owner/name`, usually `main`.
3. **What does done mean?** Ideally commands that pass (tests, lint, a
   build). If the user only has a statement, you will turn it into a
   command where you can.
4. **Does it need AWS** (read-only: which services, which region) **or a
   browser** (Playwright and headless Chromium)? Whether it needs Rust or
   Python you can usually read from the repo (`Cargo.toml`,
   `pyproject.toml`).

If the request already answers some of these, don't ask them again. Skip
anything you can read from the repo.

## 2. Look at the repo

If the repo is checked out locally (or `gh repo view <owner/name>` works),
spend a minute on it so the plan is concrete:

- The files and modules the work touches, how tests and lint run, the CI
  workflow's commands.
- Open or closed PRs on the same thing, and why they stalled.
- **The toolchain.** The base image has git, gh, the AWS CLI, Node and
  npm, jq, ripgrep and curl, and nothing else, and the agent can't install
  system packages. Go, pnpm, Python, Rust and Terraform come with the
  plan's `toolchains = [...]` (below). Done-when commands must run with
  those. If the repo needs another toolchain (Java, a pinned non-stable
  Rust), tell
  the user plainly that the runner can't check those commands today, and
  write them as statements the agent verifies instead (or stop and let the
  user decide).

## 3. Write the template

Pick a short lowercase slug (letters, digits, hyphens, at most 40) for the
work. Write the plan where the user keeps plans, or the current directory
if they don't say:

```sh
beagle sandbox plan new <slug>        # writes <slug>.md; never overwrites
```

If the file exists, pick another slug or ask; don't delete theirs.

## 4. Fill every section

Replace every `<…>` placeholder line. Be specific: file paths, names,
numbers. The agent knows nothing the plan doesn't say.

Frontmatter (between the `+++` lines):

- `title = "…"`: a human title (it shows in `ls`, scout and the phone).
- `browser = true` only if it needs a browser.
- `toolchains = [...]`, any of `"go"`, `"pnpm"`, `"python"`, `"rust"`,
  `"terraform"`, when a Done-when command (or the work) needs `go`,
  `pnpm`, `python3`/`pip`, `cargo` or `terraform`: the base image has
  none of them. List only what the repo needs; each set is its own image.
  Leave `created` alone.
- `model = "…"` and `effort = "…"` (low, medium, high, xhigh, max) only
  when the user asks for a model or effort; unset, every round uses Claude
  Code's defaults. A crew lead's plan gets them from crew.toml.
- `author = "Name <email>"` only when the user wants commits by someone
  other than the GitHub login's profile name and email.

| Section | Write |
|---|---|
| `## Goal` | One paragraph: the end state, not the steps. |
| `## Repo` | Exactly `owner/name, base <branch>`, plus `, as <login>` when the run must use a stored GitHub login other than the default (`beagle sandbox auth status` lists them). |
| `## Context` | Bullets: the files that matter, how to run tests, docs to update, prior PRs and why they failed, conventions. |
| `## Done when` | `- [ ]` items. Put each runnable check as **one code span and nothing else** on the item, e.g. `` - [ ] `npm test` ``: only then does the runner run it (in the repo root, 15-minute cap) before accepting "done". Add plain statements only for what can't be a command. At least one item. |
| `## May` | Extra permissions, or `nothing extra`. For AWS: `- AWS: s3, logs in us-east-1` (CLI service names and regions; add `s3-objects` only if it must read object contents). To use the Mac's current AWS SSO login instead of the sandbox role, end the line with `via profile <name>` (always a named, read-only profile; no `s3-objects` then). Never `iam`, `organizations`, `account`, `sso` or `identitystore`. |
| `## May not` | Extra limits: no new dependencies, don't touch a directory, keep a public API. Or `nothing extra`. |
| `## Stop when` | Cases where it should stop and ask rather than guess: a breaking API change, an unclear requirement, a failing dependency it may not fix. |
| `## PRs` | The stack, one line per PR, numbered from 01 in order: `- 01-slug: what it holds`. Only when the user wants normal-looking branches: end a line with `-> branch <name>`, or set `branch_prefix = "feature/x"` in the frontmatter (never the base, `main` or `master`). Small, reviewable steps; one line is fine for small work. |
| `## Network` | Extra hosts beyond the defaults (github, Anthropic, npm, PyPI, crates.io, STS), comma-separated, `.example.com` for a domain and its subdomains. Host names only, no IPs, no URLs. Or `defaults only`. |
| `## Budget` | Comma-separated clauses: wall clock (`2h`, `90m`), `N iterations`, `$N`, optionally `4g memory`, `4 CPUs`, `N rounds without progress`. Defaults: 4h, 30 iterations, $20. Size it to the work; say what you chose. |

Leave out `## Decisions` in a new plan. It is optional and holds answers
given between attempts (`- YYYY-MM-DD (who) Q: … A: …`, one per line),
added to an edited plan before `resume --plan`.

Write a literal `<id>` or `Vec<T>` inside backticks, or `plan check`
reads it as a leftover placeholder.

## 5. Check until it passes

```sh
beagle sandbox plan check <slug>.md
```

It prints `<slug>.md: ok` and exits 0, or one line per problem with its
line number and exits 1. Fix each problem and run it again until it
passes. Don't stop at "almost".

`plan check` doesn't validate `## Network` hosts, so re-read that line
yourself: plain host names, no `https://`, no paths, no IPs.

## 6. Hand it over

Show the user the filled plan (or its path and a short summary: goal,
repo, Done-when commands, PRs, budget), then the commands to start and
watch it, with the plan's absolute path:

```sh
beagle sandbox doctor                         # podman, images, token: all ok?
beagle sandbox run /abs/path/<slug>.md --detach
beagle sandbox                                # watch it (or: ls, logs <id> -f)
```

Mention anything it still needs before it can succeed:

- **Push access:** without the sandbox's GitHub App (`beagle sandbox auth
  status`) installed on the repo, nothing is pushed and no PRs open.
- **AWS:** a plan with an `AWS:` line needs the AWS key stored
  (`sandbox/docs/aws-setup.md`), or with `via profile <name>` a current
  login for that profile (`aws sso login --profile <name>`; check with
  `beagle sandbox auth aws --profile <name> sts get-caller-identity`).
- **Browser:** `browser = true` needs `beagle sandbox image build --browser`.
- **Toolchains:** `toolchains` needs its image built: the command `plan
  check` prints, e.g. `beagle sandbox image build --toolchains go,pnpm`
  (plus `--browser` when both are set).
- **Done-when:** any command that needs a toolchain no image has (Java,
  a pinned non-stable Rust).

Then stop. Don't run it.
