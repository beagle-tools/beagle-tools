# sandbox

`beagle sandbox` lets you hand a Claude agent one plan and walk away. You
write the plan (goal, repo, what "done" means, what it may and may not do,
the PRs you want, a budget), run `beagle sandbox run plan.md --detach`, and
leave. The agent works on it round after round inside a small, locked Linux
container until the plan's "Done when" holds. When it finishes, a stack of
draft PRs is waiting for review. When it hits something it must not or
cannot do, it stops cleanly, saves where it was, and you resume it later.

Why not just run Claude Code on your Mac? Because there it works **as
you**: your shell, files, `gh` login, cloud credentials and network. The
guard rails are permission prompts, which either keep you at the keyboard
or get pre-approved and guard nothing. In the sandbox the agent is trusted
with nothing it could misuse: every limit is enforced below it, where it
can't talk its way past.

sandbox ships inside the one `beagle` binary; it has no release of its own.

> **Status.** Everything below is built and tested against fakes,
> including the phone notifications
> ([#136](https://github.com/beagle-tools/beagle-tools/pull/136)). The
> first live end-to-end run (real GitHub App, real token, forced block and
> resume) is still to come. See [Known limits](#known-limits-and-gaps).

```text
 plan.md ──► beagle sandbox run ──► podman machine (Linux VM)
                 │                   ┌─ pod sbx-<id> ──────────────────┐
  your Keychain ─┤ short-lived       │ agent: claude -p, round by round │
  (Claude, App,  │ credentials ─────►│ user agent, no root, no sudo     │
   AWS key)      │                   │ policy hook on every command     │
                 │                   └──────────┬───────────────────────┘
                 │                              ▼ the only way out
  scout store ◄──┤ mirror                squid proxy: allowlist + log ──► internet
  events, phone ◄┘ stop, checkpoint                 ▲
                                        beagle sandbox net (watch / block)
```

## The guard rails

| Risk | Hard limit (outside the agent) | Soft limit (inside, fast feedback) |
|---|---|---|
| Changes or deletes cloud resources | Its own AWS role: `ReadOnlyAccess` plus explicit denies on writes, IAM, secrets; 1-hour keys; only for plans that ask | The policy hook stops `aws` anything but describe/list/get |
| Pushes to `main`, merges, force-pushes | Its own GitHub App: one repo per run, contents + pull requests only; rulesets on `main` refuse it | The hook stops `git push` outside `sandbox/<id>/…`, `--force`, `gh pr merge`, non-draft PRs |
| Calls hosts it shouldn't, leaks data | No route out but the squid proxy: `CONNECT :443` to an allowlist, every request logged, private addresses refused | — |
| Touches your Mac | A VM, user `agent` (no root, no sudo), read-only root, all capabilities dropped; nothing of yours mounted but its own run folder | The hook refuses writes to `/etc`, credentials, `~/.ssh` |
| Runs forever, burns money | Wall-clock, round and spend limits in the runner, which lives on the host | — |
| Spins without getting anywhere | N rounds with no commit, scout change or new output stop it (`no_progress`) | — |
| Gets stuck on auth | An auth failure ends the run (`blocked_auth`); no retry loop | — |

The first forbidden command ends the run as `critical_command`. Details:
[`docs/design.md`](docs/design.md) (threat model),
[`docs/reference.md`](docs/reference.md#the-command-policy) (the policy).

## Set it up

Once per Mac. Steps 4 and 5 are optional at first: without the GitHub App
only public repos clone and nothing is pushed; without AWS no plan gets
AWS.

1. **podman**, the container runtime:

   ```sh
   brew install podman tmux                 # tmux is for run --detach
   podman machine init                      # one shared Linux VM; run starts and stops it
   podman machine start                     # needed for image build
   ```

2. **The images.** The base is about 1 GB and has no compilers.
   `--browser` adds Playwright and headless Chromium (1.4 GB, for plans
   with `browser = true`); `--toolchains <list>` builds an image with
   exactly those toolchains (any of go, pnpm, python, rust, terraform),
   for plans with the same `toolchains = [...]`. Each set is its own
   image, and its tag lists it; with `--browser` too it is built on the
   browser image. `plan check` prints the command for a plan's image:

   ```sh
   beagle sandbox image build                           # beagle-sandbox:<version>
   beagle sandbox image build --browser                 # also beagle-sandbox-browser:<version>
   beagle sandbox image build --toolchains go,terraform # also beagle-sandbox-go-terraform:<version>
   ```

   The proxy image is built on the first run. Rebuild after upgrading
   `beagle`: the tags carry its version.

3. **Claude's token.** The agent signs in with your subscription, not an
   API key:

   ```sh
   claude setup-token                       # opens the browser, prints a token
   pbpaste | beagle sandbox auth set-claude # or run it bare and paste (echo is off)
   ```

4. **The GitHub App**, the agent's own identity: a personal App with
   contents and pull-requests write, installed on chosen repos, and
   rulesets on `main`. About 10 minutes:
   [`docs/github-setup.md`](docs/github-setup.md). It ends with
   `beagle sandbox auth set-github --app-id <n> --installation-id <n> --key app.pem`
   and `beagle sandbox auth check-github <owner/repo>`.
   Or skip the App and run as your own personal GitHub login (commits and
   draft PRs show as you; the policy hook and the rulesets are the limits):
   `beagle sandbox auth set-github-user <your-login>`, see
   [`docs/github-user.md`](docs/github-user.md). Store more than one
   login and a plan runs as its repo's account from your mapping file
   (`~/.config/beagle/github.toml`, `[orgs]`/`[repos]`), or picks one with
   `as <login>` in `## Repo`.

5. **The AWS role** (optional), in your personal account only: a
   CloudFormation stack and one key:
   [`docs/aws-setup.md`](docs/aws-setup.md). It ends with
   `aws iam create-access-key … | beagle sandbox auth set-aws` and
   `beagle sandbox auth aws sts get-caller-identity`.

6. **Check:**

   ```sh
   beagle sandbox doctor                    # podman, the machine, images, tmux, Claude's token
   beagle sandbox auth status               # Claude, GitHub, AWS: stored or not (never the values)
   ```

Credentials live in the macOS Keychain and reach the container only as
environment variables on each `podman exec`: never on a command line, in a
file or in `podman inspect`.

### Host-user mode (recommended)

By default podman, its machine and the run folders are yours, so a
runtime bug or a mis-mount could reach your home. Host-user mode gives
them to a separate standard macOS user, `beaglesbx`; `beagle` keeps
running as you (it needs your Keychain) and calls podman through one
narrow sudo rule. Once, from your own account:

```sh
sudo sandbox/deploy/host-user/setup.sh   # user + group beaglesbx, shared folder, sudoers rule, its machine
# log out and back in, so you are in group beaglesbx
sudo -n -u beaglesbx -H /opt/homebrew/bin/podman machine start
beagle sandbox image build               # the images now live in beaglesbx's machine
beagle sandbox doctor                    # "runtime user: beaglesbx via sudo", "the machine can't read /Users/<you>"
```

What changes:

- Every podman call becomes `sudo -n -H -u beaglesbx -- /opt/homebrew/bin/podman …`.
  The rule in `/etc/sudoers.d/beagle-sandbox` allows only that binary, only
  as `beaglesbx`. Credential variables (`CLAUDE_CODE_OAUTH_TOKEN`, `GH_*`,
  `GIT_*`, `AWS_*`) cross sudo through its `env_keep`, still never on a
  command line; any other name makes the call fail.
- Run folders move to `/Users/Shared/beagle-sandbox/runs/<id>/` (group
  `beaglesbx`, an inherited ACL so both users can read and write them).
  Runs from before stay in `~/.local/state/beagle/sandbox/`.
- `beaglesbx`'s machine shares only `/Users/Shared/beagle-sandbox`, not
  `/Users`, and `beaglesbx` isn't in `staff`, so neither can read your home.
- It is on while `/etc/beagle/sandbox-host-user.toml` exists.
  `BEAGLE_SANDBOX_HOST_USER=off` turns it off for one shell;
  `BEAGLE_SANDBOX_HOST_USER=<user>` turns it on without the file.

On a managed Mac, creating a user from the command line may raise a
security alert, and an MDM that manages `/etc/sudoers` may remove the rule
later (`doctor` then fails on podman). Undo:

```sh
sudo -u beaglesbx -H /opt/homebrew/bin/podman machine rm -f
sudo rm /etc/sudoers.d/beagle-sandbox /etc/beagle/sandbox-host-user.toml
sudo dscl . -delete /Users/beaglesbx && sudo dscl . -delete /Groups/beaglesbx
sudo rm -rf /Users/beaglesbx /Users/Shared/beagle-sandbox
```

## Write a plan

```sh
beagle sandbox plan new fix-retry          # writes fix-retry.md, the template
$EDITOR fix-retry.md                       # replace every <…> line
beagle sandbox plan check fix-retry.md     # lists what's wrong; exit 0 when ready
```

Or let Claude do it: the [`/sandbox-plan`](../skills/sandbox-plan/SKILL.md)
skill asks a few questions, writes and fills the plan, runs `plan check`
until it passes, and prints the `run` command (it never starts the run).

A plan is Markdown: TOML frontmatter between `+++` lines (`title`; add
`browser = true` to run in the browser image, `toolchains = ["go",
"rust"]` (any of go, pnpm, python, rust, terraform) for a repo that needs
`go`, `pnpm`, `python3`/`pip`, `cargo` or `terraform`, and
`model = "sonnet"` / `effort = "high"` (one of low, medium, high, xhigh,
max) to choose Claude Code's model and effort for every round; unset, it
uses Claude Code's defaults), then
these ten sections,
every one filled in. The plan is the agent's whole brief, so be concrete. A
filled example: [`examples/plan.md`](examples/plan.md). The frontmatter
takes only `title`, `created`, `browser`, `toolchains`, `model`, `effort`,
`branch_prefix` and `author`: `plan check` refuses any other key, so a
misspelt setting never runs silently on the default. The login is not
one of them; it goes on the Repo line (`, as <login>`).

agentd (`beagle agent`) can write and run plans itself: a manifest with
`runner: sandbox` and a `plan:` block runs as one sandbox run per agentd
run ([Sandbox steps](../agent/docs/manifests.md#sandbox-steps); a whole
example job in [`agent/examples/sandboxed`](../agent/examples/sandboxed/)).

| Section | What to write |
|---|---|
| `## Goal` | One paragraph: what should exist when this is done. Describe the end state, not the steps. |
| `## Repo` | `owner/name, base <branch>`, e.g. `you/widgets, base main`. One repo; the GitHub App must be installed on it to push. |
| `## Context` | What the agent should know before it starts: the files that matter, docs, prior PRs and why they failed, how tests run. |
| `## Done when` | A `- [ ]` checklist. An item that is **one code span** (`` - [ ] `cargo test -p client` ``) is a command the runner itself runs in the repo when the agent claims done (15-minute cap); if it fails, the claim is dropped. Other items are statements the agent must verify and cite. Prefer commands. |
| `## May` | Extra things it may do, or "nothing extra". `- AWS: s3, logs in us-east-1` here is what gives a plan AWS (add `s3-objects` to read object contents). |
| `## May not` | Extra limits on top of the built-in forbidden list (no new dependencies, don't touch `api/`). |
| `## Stop when` | Situations where it should stop and ask you rather than push on. Each ends the run as `agent_blocked`. |
| `## PRs` | The stack, one line per PR in order: `- 01-slug: what it holds`, numbered 01, 02, … Each becomes a draft PR based on the one before. |
| `## Network` | Hosts to allow beyond the defaults (github, Anthropic, npm, PyPI, crates.io, STS, plus the Go and Terraform registries for plans that list go or terraform), or "defaults only". `.example.com` covers subdomains. |
| `## Budget` | Comma-separated clauses, any order, each optional: `2h` (or `90m`), `15 iterations`, `$10`, `4g memory`, `4 CPUs`, `3 rounds without progress`. Defaults: 4h, 30 iterations, $20, 4g, 4 CPUs, 3. |
| `## Decisions` | Optional. Answers given between attempts, one per line: `- 2026-12-11 (lead) Q: retry on 429 too? A: yes, same backoff.` Add it to an edited plan to answer an `agent_blocked` stop, then `resume --plan`; the agent follows these and doesn't ask again. |

`plan check` fails on a missing, empty, duplicate or unknown section
(`## Decisions` is the one optional one; each of its lines must be a dated
`Q: … A: …`),
leftover `<placeholder>` text (write a literal `<id>` in backticks), a Repo
without `owner/name` and `base <branch>`, a Done when without a `- [ ]`
item, PRs lines out of order, a Budget it can't read, a bad `AWS:` line,
a host in `## Network` that `net allow` would refuse (an IP, a port, a
stray character), a `browser` that isn't `true` or `false`, and a
`toolchains` that isn't a list of `"go"`, `"pnpm"`, `"python"`, `"rust"`
and `"terraform"`. It prints `<file>: ok` (naming the image and the
command that builds it when it isn't the base) and exits 0 when the plan
can run.

## Run it

```sh
beagle sandbox run fix-retry.md --detach   # in tmux session beagle-sandbox-<id>; prints the id
beagle sandbox run fix-retry.md            # the same, in the foreground; exit code = stop reason
beagle sandbox run fix-retry.md --max-rounds 1   # a quick try: one round only
```

`run` checks the plan and Claude's token, gives the run an id
(`<plan slug>-<4 hex>`, e.g. `fix-retry-3f9a`; the slug is the `title`,
lowercased with `-` between words and cut to 40 characters on a `-`, or
the file name when the title has no letters or digits) and a run folder
(`~/.local/state/beagle/sandbox/<id>/`), starts the podman machine, brings
up the network, proxy and pod, clones the repo into the container and
starts round 1. Each round is one `claude -p` with the rules, the plan,
the budget left and the latest checkpoint; the agent does one step, commits,
writes a checkpoint and its progress, and the runner checks every limit
before the next. With `--detach` you can close the terminal; for a closed
lid, keep the Mac awake with server mode.

Watch it:

```sh
beagle sandbox                             # the TUI: every run, live (on a terminal)
beagle sandbox ls                          # every run: status, attempt, round, spend, reason
beagle sandbox logs fix-retry-3f9a -f      # the runner's log: rounds, the agent's text and tool calls
beagle sandbox net fix-retry-3f9a          # its traffic, live: host, status, bytes, allowed/DENIED
beagle sandbox net fix-retry-3f9a --json   # the same as JSON lines (--no-follow to print and exit)
tmux attach -t beagle-sandbox-fix-retry-3f9a   # the detached runner itself
```

**The TUI.** `beagle sandbox` with no arguments, on a terminal, lists
every run and re-reads the run folders every 2 s:

```text
╭ sandboxes · 3 runs · 1 live ──────────────────────────────────────────────╮
│  ID             PLAN               STATUS   ATT ROUND SPEND / BUDGET  ...  │
│▶ fix-retry-3f9a Fix the retry loop running  1   3/10  $1.25 / $5.00   ...  │
│  add-docs-77c1  Write the API docs blocked  2   4/10  $2.10 / $5.00   ...  │
╰───────────────────────────────────────────────────────────────────────────╯
```

The status is `running`, `blocked` (`blocked_auth`, `agent_blocked`,
`critical_command`), `done`, `stopped` (a limit), `killed`, `failed`, or
`orphaned` when the runner is gone.

| Key | Does |
|---|---|
| `enter` | The run's overview: state, the PR stack, the latest checkpoint, the log tail |
| `n`, `tab` | Its traffic, live, as in `net <id>` |
| `d` / `a` | Block / allow the traffic row's host (after a confirm) |
| `s` / `R` | Stop / resume (`resume --detach`), each after a confirm; output in `<run>/logs/tui-<verb>.log` |
| `o` | Page its scout project (and the lead's task, for a run that reports into one) |
| `y` / `Y` / `i` | Copy the row, the `beagle://sandbox/<id>` link, the id |
| `r`, `b` / `esc`, `?`, `q` | Reload, back, the keys, quit |

**The network**, while it runs:

```sh
beagle sandbox net fix-retry-3f9a block telemetry.example.com   # refused from the next request
beagle sandbox net fix-retry-3f9a allow docs.rs                 # allowed now (also lifts a block)
beagle sandbox net fix-retry-3f9a rules                         # the allow and block lists
```

Changes apply without a restart and survive a resume; each is logged and
shows in the run's scout log. A domain is a host name, or `.example.com`
for it and its subdomains.

**Stop it** whenever you like:

```sh
beagle sandbox stop fix-retry-3f9a         # ends the round, checkpoints, pushes WIP, tears down
```

## When it stops

Every run ends with one reason. The exit code of `run` (and `resume`) is
the reason's code:

| Reason | Exit | Why | What you do |
|---|---|---|---|
| `done` | 0 | The agent claimed done and every runnable Done-when command passed | Review the draft PRs |
| `blocked_auth` | 10 | A credential was missing, expired or refused (Claude, GitHub or AWS) | Fix it (`auth set-claude`, the App, `auth set-aws`), then `resume` |
| `critical_command` | 11 | The agent tried a forbidden command | Read the checkpoint and `logs/`; tighten the plan; `resume` |
| `budget` | 12 | Spend or round limit reached | `resume --plan <edited>` with a bigger Budget, or `--max-rounds N` |
| `timeout` | 13 | Wall clock reached | `resume --plan <edited>` with more time |
| `no_progress` | 14 | N rounds in a row with no commit, scout change or new output | Read the checkpoint; clarify the plan; `resume --plan` |
| `agent_blocked` | 15 | A `## Stop when` case, or it needs a decision or something out of reach | Answer it in the plan; `resume --plan` |
| `killed` | 16 | `beagle sandbox stop`, a signal, or the container died | `resume` when ready |
| `failed` | 1 | It couldn't start: podman, a missing image, the clone | `logs <id>`, fix, run again |

Whatever the reason, the stop runs the same sequence before the containers
go:

1. **Checkpoint.** The agent's own checkpoint from that round if it wrote
   one; otherwise it gets one short extra turn (3 minutes, 6 turns) to
   write one; otherwise the runner writes it from its state, log and git.
   It has `## Done`, `## In progress`, `## Blocked by`, `## Next` and
   `## Learned`, and is saved as `checkpoint.md` and `checkpoints/NNN.md`
   in the run folder.
2. **WIP push.** Uncommitted work becomes one `WIP: sandbox <id> stopped
   (<reason>)` commit, pushed (never forced) to the current
   `sandbox/<id>/NN-…` branch, else `sandbox/<id>/wip`. Never the base.
3. **Bundle.** If it couldn't push (no GitHub App, a GitHub auth failure,
   a failed push), the commits go to `out/wip.bundle` in the run folder
   instead, and `resume` picks them up from there. If origin already has
   `HEAD` on that branch, there is nothing to push or bundle, and the log
   says the branch is up to date on origin.
4. **Notification.** A push to your phone through `beagle serve`:
   "Sandbox · blocked" with the reason and the next step, "Sandbox · done"
   with the number of draft PRs, or a failure on budget or timeout.
   `killed` sends nothing.
5. **Teardown.** Pod, proxy, network and volume are removed, and the
   podman machine stops when no other sandbox is running. The run folder
   stays.

## Resume

```sh
beagle sandbox resume fix-retry-3f9a                       # after fixing what blocked it
beagle sandbox resume fix-retry-3f9a --plan fix-retry.md   # with an edited plan (same repo)
beagle sandbox resume fix-retry-3f9a --max-rounds 2        # allow 2 more rounds
beagle sandbox resume fix-retry-3f9a --detach              # in tmux, as for run
```

A resume is the run's next **attempt**: same id and run folder, fresh
credentials, new containers, a fresh clone with the checkpoint's branch
checked out (from origin, or from `out/wip.bundle`). The first prompt says
why the last attempt stopped and where things stand, then gives the
checkpoint. Nothing else from the old container survives.

Limits carry across attempts: rounds, turns, spend and wall-clock time all
add up, so the plan's Budget covers the whole run, not each attempt. A run
that has used a limit is refused until you make room:

- `--plan <edited.md>`: an edited plan for the same repo. Its Budget
  becomes the limits and it replaces the run's `plan.md`. Use it to
  clarify the goal or answer an `agent_blocked` question too.
- `--max-rounds N`: N more rounds, within the plan's iterations.

Without either, earlier caps stay. That includes a `run --max-rounds 1`
quick try: resuming it needs `--max-rounds` (or `--plan`).

`resume` refuses a run that is still running, one that ended `done`, and an
`orphaned` one (the runner died without stopping it: `stop <id>` tears it
down first).

## Follow it in scout and on the phone

The agent keeps its own scout project, tasks and log, and the runner
mirrors it into your scout store as **`sandbox-<id>`** while it runs, with
the runner's own events (each round, the stop, the push, network changes)
merged into the log:

```sh
beagle scout show sandbox-fix-retry-3f9a   # or the scout TUI: sandbox projects carry a sandbox tag
```

The phone sees the same project through `beagle serve` and the Beagle app's
Scout tab, and gets the stop notifications above. The mirror is read-only
and marked with the link `beagle://sandbox/<id>`; a folder of yours with
the same name and no such link is never overwritten.

To log into a task you already track instead (a `beagle crew` lead's),
name it: the run then makes no project of its own, appends its log lines
to that task (prefixed `sbx-<id>:`) and links itself and its PRs from it,
but never changes the task's or the project's status:

```sh
beagle sandbox run fix-retry.md --detach --scout-project alpha --scout-task 03
```

`resume` keeps the task unless given the flags again. The project and
task must exist and be open; see `docs/reference.md`, "The scout mirror".

## The draft PR stack

Each `## PRs` line becomes a branch `sandbox/<id>/NN-slug` and a draft PR
whose base is the previous line's branch (the first one's is the plan's
base). To make the branches look like any other, set
`branch_prefix = "feature/retry"` in the plan's frontmatter
(`feature/retry/NN-slug`) or end a line with `-> branch fix/retry-policy`;
the hook pushes only to those and `sandbox/<id>/…`, never the base, `main`
or `master`. Commits are by the GitHub identity (a login's profile name
and public email, else its noreply address) unless the frontmatter sets
`author = "Name <email>"`. The agent drives it with `sbx-pr`, a tool in the image:

| In the sandbox | What it does |
|---|---|
| `sbx-pr start 02-client-retries` | Branch from 01's tip (or check it out if it exists) |
| `sbx-pr open` | Push the branch, open or reuse its draft PR titled `[02/03] …`, and refresh the stack table in every PR's body |
| `sbx-pr restack` | After a fix lower down, rebase every later branch onto it and push with `--force-with-lease` (only ever to its own stack branches) |
| `sbx-pr status` | Each branch's state |

When the run ends, `ls`, the TUI, the checkpoint (`prs`, `stack`) and the
"done" notification list the PRs. Review them bottom up; merging is yours,
the App can't.

## Known limits and gaps

- **The policy hook reads command lines, not programs.** It doesn't look
  inside scripts or interpreters (`bash script.sh`, `python -c`,
  `node -e`, `make`, `npm run`), `source`, git aliases from config or
  `include.path`, archives extracted into protected paths, or `nc`/`ssh` to
  raw IPs. A curl POST to an allowed host is possible. `gh pr edit` and
  `comment` aren't checked to be on the sandbox's own PRs. The hard layers
  (IAM, the App and rulesets, the proxy, the VM) still hold.
- **The agent can delete `out/stop.json`**; the runner also reads the
  hook's log, so a forbidden command still stops the run.
- **Spend is an estimate.** With a subscription token nothing is billed
  per token; the dollar budget is Claude Code's own estimate. Round and
  wall-clock limits are exact.
- **`run --max-rounds 1` can't resume** without `--max-rounds` or `--plan`:
  the cap is saved with the run.
- **Toolchains: Node in every image, the rest on request.** The base
  carries git, gh, the AWS CLI, Node and npm, jq, ripgrep and curl, and
  the agent can't apt-install (no root, read-only root). Go, pnpm, Python
  3, Rust (stable) and Terraform come with `toolchains = [...]`; Java and
  the rest aren't in any image yet, and a repo whose `rust-toolchain.toml`
  pins another Rust can't fetch it (rustup's host isn't allowed).
- **Done-when statements aren't checked by the runner**, only items that
  are one code span. Write commands where you can.
- **AWS read-only still reads some secrets:** `ReadOnlyAccess` returns
  Lambda environment variables, ECS task definitions, CloudFormation
  parameters, EC2 user data, DynamoDB items and log events. Give AWS only
  to plans that need it.
- **Keychain items are readable by `/usr/bin/security`** without a
  dialog, so they survive `beagle update` and rebuilds (`beagle` is
  ad-hoc signed, so each build is a new app to the Keychain; Apple's tool
  is not). Any process running as you could read them that way; it could
  already run `beagle` to the same effect.
- **Runs as you on the Mac unless host-user mode is set up**
  ([above](#host-user-mode-recommended)). In host-user mode a `beaglesbx`
  that escaped the VM could still edit any run folder (plan, `net/` lists),
  since both users share them; it can't reach your home.
- **The lid.** Closed-lid runs rely on server mode keeping the Mac awake;
  podman's VM with the lid closed is untested.
- **No live end-to-end run yet** with a real App and token; every path is
  tested against fakes and by hand with dummy credentials.
- **PRs:** stop-time WIP PRs aren't titled "WIP:", and there is no summary
  written into the top PR beyond the stack table in every body.
- **Phone:** read-only. The iPhone app's Sandbox tool shows each run's
  status, checkpoint, PR stack and recent traffic (a push opens its run),
  but stopping and resuming stay on the Mac.
- **`net` ids:** a sandbox can't be called `up` or `down`.

## Troubleshooting

| Symptom | Fix |
|---|---|
| `run` exits 10 at once with a `set-claude` hint | No Claude token stored: `claude setup-token`, then `beagle sandbox auth set-claude`. |
| `auth status` or `doctor` says the Keychain wants approval | An item stored by an older build (or a dev build) that this build can't read: run the `auth set-*` command it names once. From then on upgrades keep it. |
| "the Keychain did not answer within 10 s" | The login Keychain is locked: unlock it (`security unlock-keychain`) and try again. |
| `run` fails: image not built | Run the command the error (or `plan check`) prints: `beagle sandbox image build`, with `--browser` for `browser = true` plans and `--toolchains <list>` for `toolchains` plans; rebuild after upgrading `beagle`. |
| `go`/`pnpm`/`cargo`/`python3`/`terraform` not found in a run | Add it to the plan's `toolchains = [...]` and build the image `plan check` names. |
| `doctor`: `podman machine: none` | `podman machine init`. A stopped machine is fine: `run` starts it. |
| `run --detach`: tmux not found | `brew install tmux`. |
| `doctor`: podman fails with "a password is required" | Host-user mode without its sudo rule: run `sudo sandbox/deploy/host-user/setup.sh` again (an MDM may have removed `/etc/sudoers.d/beagle-sandbox`), or `BEAGLE_SANDBOX_HOST_USER=off`. |
| `doctor`: can't write `/Users/Shared/beagle-sandbox/runs` | Log out and back in after setup, so you are in group `beaglesbx`. |
| `doctor`: "sudo drops `NAME`" | A new credential variable: add it to `KEEP_ENV` in `setup.sh` and `KEPT_ENV` in `tui/src/host.rs`, then re-run setup. |
| `run` ends `failed` at the clone | A private repo without the App: install the App on the repo (`docs/github-setup.md` step 3) and check `auth check-github <owner/repo>`. |
| The log says the push was skipped, "no GitHub token" | No App stored. Work is in `out/wip.bundle`; set up the App and `resume`. |
| The agent can't reach a host (`DENIED` in `net`) | `beagle sandbox net <id> allow <host>` now, and add it to `## Network` for next time. |
| A block didn't take effect | Change lists only with `net block`/`allow`: an editor that saves by renaming makes squid drop the list (it fails open). `block` checks for this and exits 1. |
| `ls` shows `orphaned` | The runner died (restart, kill). `beagle sandbox stop <id>` tears it down; then `resume`. |
| `resume` is refused: "N of N rounds are used" | The run used its limits: `--max-rounds N` or `--plan` with a bigger Budget. |
| It stops with `no_progress` while doing slow work | Raise it in the Budget: `5 rounds without progress`. |
| `plan check`: placeholder text in a line with `<id>` | Put literal angle brackets in backticks. |
| No `sandbox-<id>` project in scout | Check `beagle scout root` is your store, and `mirror_error` in the run folder's `status.json`. |
| `stop` takes minutes | It waits (up to 6 minutes) for the checkpoint turn, the push and teardown. |

Still stuck: `beagle sandbox logs <id>`, and the run folder
`~/.local/state/beagle/sandbox/<id>/` (host-user mode:
`/Users/Shared/beagle-sandbox/runs/<id>/`) (`state.json`, `checkpoint.md`,
`logs/`).

## Learn more

| Doc | What's in it |
|---|---|
| [`docs/reference.md`](docs/reference.md) | A run step by step, the run folder, the scout mirror, credentials, the image, the command policy, the network, the code layout |
| [`docs/design.md`](docs/design.md) | The design and threat model: components, stop reasons, checkpoint format, identities, stacked PRs |
| [`docs/github-setup.md`](docs/github-setup.md) | The GitHub App and the `main` rulesets |
| [`docs/aws-setup.md`](docs/aws-setup.md) | The read-only AWS role and what it can and can't do |
| [`examples/plan.md`](examples/plan.md) | A filled plan |
| [`../skills/sandbox-plan/`](../skills/sandbox-plan/SKILL.md) | The `/sandbox-plan` skill |
