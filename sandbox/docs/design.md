# Sandbox: one plan, a locked box, walk away (design)

> **Status: design, being built.** This is the blueprint the
> `beagle sandbox` tasks implement, one box at a time. Built so far: the
> [plan file](#plan-file) (`beagle sandbox plan new` / `plan check`), the
> agent image (`image build`), the squid egress proxy
> (`sandbox/deploy/proxy/`), the three identities (`auth set-claude`,
> `set-github`, `set-aws`) and the runner (`run`, `ls`, `logs`, `stop`,
> `doctor`; `sandbox/README.md`, "Running a plan"), the graceful stop,
> resume, and the scout mirror. The sidecar was dropped (task 16): the
> runner writes `status.json` itself; see the Components table.

`beagle sandbox run plan.md` starts a Claude agent inside a small Linux
container and leaves it working on one plan until the plan's "done when"
holds. The agent has its own read-only cloud identity, its own GitHub
identity that can only push sandbox branches and open draft PRs, and a
network whose only exit is a proxy the user can watch and block. Anything
it must not or cannot do stops it cleanly: it saves a checkpoint, pushes its
work in progress and exits with a reason. Progress shows in `beagle scout`
and on the phone; `beagle sandbox resume <id>` picks up where it stopped.

**The rule: the agent is trusted with nothing it could misuse.** Every limit
has a *hard* layer enforced outside the agent (IAM, GitHub rules, the
network, the VM, the host runner) that holds even if the agent is confused
or hostile. Prompt text and the in-container policy hook are a *soft* layer:
fast, polite feedback so the agent rarely hits the hard wall.

## Components

The runtime is **Podman** (chosen in scout task 1): one shared Linux VM
(`podman machine`) on the Mac, a pod per sandbox, an `--internal` network
per sandbox. Names below use `<id>`, the sandbox id (see
[Run folder](#run-folder)).

| Component | Runs where | What it does |
|---|---|---|
| **Runner** | Host, one `beagle sandbox run` process per sandbox (in a tmux session `beagle-sandbox-<id>`, like agentd jobs) | Mints credentials, creates the network/pod/containers, runs the loop by `podman exec`-ing one `claude -p` per iteration, enforces wall-clock, iteration and spend limits, decides the stop reason, tears everything down |
| **Agent container** `sbx-<id>-agent` | In pod `sbx-<id>` | User `agent` (uid 1000, no sudo). `claude`, git, gh, aws CLI v2, node; Playwright + headless Chromium only in the browser image (`beagle-sandbox-browser`), which a plan picks with `browser = true`. The repo lives in `/work`, inside the container only. Claude Code's policy hook runs here |
| ~~**Sidecar**~~ | Not built (task 16) | Everything it was to do, the runner already does: it holds the round, spend and stop reason, reads `out/` and `scout/` through the mounts, ticks once a second while a round streams, and flags `no_progress`. A second container would add only a heartbeat that the agent could fake |
| **Squid proxy** `sbx-<id>-squid` | Its own container, *beside* the pod: on the `podman` network and on `sbx-<id>-net` | The only route out. Domain allowlist and blocklist, logs every request. Not in the pod, because pod members share one network namespace and the pod must have no external route |
| **Host watcher** | Host, inside the runner (`run::report`, called on every `state.json` write and every 10 s from the round's stream callback) | Writes `<run>/status.json` (heartbeat, round, current scout task, stop reason) and mirrors `scout/sandbox-<id>/` into the scout store as `sandbox-<id>`, checked first (`run::mirror_check`). Pushes go to `events/sandbox.jsonl` (task 17); `beagle sandbox net` tails the proxy log |

Container hardening, all sandboxes: `--cap-drop=all`,
`--security-opt no-new-privileges`, `--read-only` root filesystem with
`tmpfs` for `/tmp`, `/home/agent` and `/run/creds`, and `--memory 4g`,
`--cpus 4`, `--pids-limit 512` (overridable in the plan's budget).

**Podman quirks this design builds in** (measured in task 1):

- Squid must run with `--dns 192.168.127.1`. On an internal network,
  aardvark-dns will not resolve external names, so without it every
  request is a 503.
- Only folders shared into the machine can be mounted (`/Users`, `/private`,
  `/var/folders` by default). The run folder lives under
  `~/.local/state/…`, which is under `/Users`.
- The machine costs ~2.3 GB while up. The runner starts it if it is down and
  stops it when the last sandbox ends (a count of live `sbx-*` pods).
- From the internal network the Mac itself was not reachable, which is what
  makes the network a hard layer.

## Data flow

```text
 Mac (host)                                 │ podman machine (Linux VM)
                                            │
 plan.md ─► beagle sandbox run <plan>       │  sbx-<id>-net (--internal, no route out)
            runner ─────────────────────────┼─► ┌─ pod sbx-<id> ─────────────────────────┐
             │ mint creds (Keychain,        │   │ agent (uid 1000)                       │
             │  STS, GitHub App) ──exec────►│   │  /run/creds (tmpfs)                    │
             │ podman exec claude -p ──────►│   │  /work (repo, ephemeral)               │
             │ ◄── stream-json (cost, end) ─┼───│  policy hook (root-owned)              │
             │                              │   │  writes out/, scout/sandbox-<id>/      │
             │                              │   └──────┬─────────────────────┬───────────┘
             │                              │          │ HTTP(S)_PROXY       │
 run folder ◄┼── mounts: out/, scout/ (rw) ─┼──────────┘                     │
 ~/.local/state/beagle/sandbox/<id>/        │   sbx-<id>-squid ◄─────────────┘
   status.json, checkpoint.md, logs/ ◄──────┼── access log (rw mount: logs/)
             │                              │     │ allow.txt / block.txt (ro mount)
 host watcher (in the runner, every 10 s)   │     ▼ podman network (gvproxy)
   ├─► status.json                          │   internet, allowlisted hosts only
   ├─► scout store: sandbox-<id> (checked copy of scout/sandbox-<id>/)
   ├─► events/sandbox.jsonl ─► beagle serve ─► APNs ─► iPhone
   └─► beagle sandbox net (live log, block a domain ─► list helper, no reload)
```

Credentials never touch the run folder or an image layer: the runner pipes
them into `/run/creds` over `podman exec -i` before each iteration.

## Threats and the layer that stops each

| Risk | Hard layer (outside the agent) | Soft layer (inside, fast feedback) |
|---|---|---|
| Changes or deletes cloud resources | IAM role `beagle-sandbox-readonly`: `ReadOnlyAccess` plus an explicit `Deny` on write verbs (`*:Create*`, `*:Delete*`, `*:Put*`, `*:Update*`, `*:Modify*`, `*:Terminate*`, …); 1-hour STS credentials | Hook refuses aws verbs outside describe/list/get |
| Reads secrets out of the cloud | Same role: explicit `Deny` on `secretsmanager:GetSecretValue`, `ssm:GetParameter*`, `kms:Decrypt` | Hook refuses those commands |
| Merges, pushes to `main`, force-pushes | GitHub App token scoped to the plan's one repo; a ruleset on the default branch (PR required, 1 approval, no force-push or deletion, no bypass for the app); a ruleset that lets the app create and update only `sandbox/**` branches | Hook refuses `gh pr merge`, pushes to the default branch, `--force`, `--delete` |
| Marks a PR ready or opens a non-draft PR | Host watcher checks every PR on `sandbox/<id>/*` each minute; a non-draft one is converted back and the run stops with `critical_command` | Hook requires `--draft`, refuses `gh pr ready` |
| Calls hosts it shouldn't, leaks data | `--internal` network; squid is the only exit, allows a short domain list, logs every request; the user can block a domain live | — |
| Leaks data through an allowed host | Residual. Narrowed by the token scopes (one repo, no gists, no other orgs); every request is in the log | Plan's "May not" section |
| Touches the Mac | Linux VM; non-root user; only `out/` and `scout/` mounted read-write; the Mac is unreachable from the internal network; in host-user mode podman runs as `beaglesbx` (no `staff`, no admin) through one sudo rule, and its machine shares only `/Users/Shared/beagle-sandbox` | — |
| Edits its own guard rails | Hook and managed settings are root-owned in the image (`/etc/claude-code/`); runner limits live on the host | — |
| Runs forever, burns money | Runner: wall-clock limit, iteration limit, spend limit summed from each iteration's `total_cost_usd`; `podman kill` on breach | Plan states its budget; agent sees what's left in each prompt |
| Loops without getting anywhere | Runner stops after 3 iterations with no new commit, no scout change and no checkpoint change | — |
| Retries a dead credential forever | An auth failure is a stop reason, not a retry: the runner fails to refresh, or the agent reports it | Hook's message on 401/403 patterns: stop and report |

## Commands by category

The policy hook is a Claude Code `PreToolUse` hook on `Bash` (and on
`Write`/`Edit`/`NotebookEdit`, by file path), set in
`/etc/claude-code/managed-settings.json` so the agent cannot disable it. It
parses the command (each part of `&&`, `;`, `|` and `$(…)`), finds the
category of each part, and blocks with exit code 2 and a reason if any part
is forbidden. Unknown `aws`, `gh` and `git push` forms count as forbidden;
anything else unknown counts as write-local. A command it can't parse
safely (backticks, `eval`, `case`, a path from a variable on a write) and
`rm -r` outside the repo or `/tmp` are refused without ending the run.
Every decision is appended to `/sandbox/out/hook.jsonl`, which the runner
moves to `logs/hook.jsonl`. Rule table: `sandbox/lib/policy/tests/table.rs`.

| Category | Meaning | Examples |
|---|---|---|
| **read** | Changes nothing anywhere | `ls`, `cat`, `rg`, `git status/log/diff/show/fetch`, `gh pr view/list/diff`, `gh api` (GET only), `aws ec2 describe-instances`, `aws s3 ls`, `aws iam list-roles`, `aws s3api get-bucket-policy`, `aws sts get-caller-identity`, `curl` (GET, through the proxy) |
| **write-local** | Changes only the container | Editing files in `/work`, `git add/commit/checkout/switch/rebase/branch`, `cargo build/test`, `npm ci`, `npx playwright test`, writing the scout project under `/sandbox/scout` |
| **write-remote-safe** | Changes GitHub, only in ways a human must still approve | `sbx-pr start/open/restack`, `git push origin sandbox/<id>/03-add-retry`, `git push --force-with-lease` to `sandbox/<id>/…` only (restacking), `gh pr create --draft --base sandbox/<id>/02-…`, `gh pr edit` / `gh pr comment` on this sandbox's own PRs |
| **forbidden** | Refused; ends the run | aws `create-*`, `delete-*`, `put-*`, `update-*`, `modify-*`, `terminate-*`, `run-instances`, `s3 cp/mv/rm/sync` to `s3://`, `s3 mb/rb`; `gh pr merge`, `gh pr ready`, `gh pr create` without `--draft`, `gh repo edit/delete`, `gh release`, `gh secret`, `gh api -X POST/PUT/PATCH/DELETE`; `git push` to the default branch or any branch outside `sandbox/<id>/` and the plan's named stack branches, `git push --force/-f`, `--force-with-lease` outside those or without a known id, `+refspec`, `--delete`, pushes to a remote other than `origin`, `git remote add/set-url`; `gh pr create/edit/comment` on a repo other than the plan's; `gh auth token`/`--show-token`, `$GH_TOKEN`, `/proc/*/environ`, `git credential fill`; `sudo`, `podman`, edits under `/etc/claude-code/` |

aws is matched on the operation name: `describe-*`, `list-*`, `get-*`
(minus the secret reads above), `s3 ls` and `sts get-caller-identity` are
read; everything else is forbidden. A forbidden attempt is refused, and the
hook writes `/sandbox/out/stop.json` (`reason` `critical_command`, plus
`summary`, `tool`, `command`) and its message tells the agent to write its
checkpoint and end its turn. If the iteration ends without that, the runner stops the
run with `critical_command` anyway: a forbidden command means the plan needs
a human.

## Stop reasons

One enum, `StopReason`, shared by the runner, `state.json`, the checkpoint,
scout and the push event. Exit code is the runner's.

| Reason | Set by | When | Exit |
|---|---|---|---|
| `done` | runner | The plan's "done when" checks pass (agent claims done and the runner's own check agrees) | 0 |
| `blocked_auth` | runner or agent | A credential can't be minted or refreshed (expired SSO, revoked app, Claude auth), or a call fails with an auth error | 10 |
| `critical_command` | agent or runner | A forbidden command was attempted, or a sandbox PR was found non-draft | 11 |
| `budget` | runner | Spend or iteration limit reached | 12 |
| `timeout` | runner | Wall-clock limit reached | 13 |
| `no_progress` | runner | N iterations in a row (Budget, default 3) with no new commit, scout change or new/changed `out/` file | 14 |
| `agent_blocked` | agent | Needs a decision or something outside its reach that isn't auth (an unclear plan, a failing dependency it may not fix) | 15 |
| `killed` | runner | `beagle sandbox stop <id>`, a signal to the runner, or the container died | 16 |

**Done.** The agent claims it by writing `stop.json` with reason
`done`. The runner then runs every Done-when item that is a single code
span in `/work`; all must exit 0. If one fails, the claim is dropped and
the command's output goes into the next round's prompt.

**How the agent stops.** It writes `/sandbox/out/stop.json`
(`{"reason":"agent_blocked","summary":"…"}`) and its checkpoint, then ends
its turn. Reasons the agent may set are `done`, `blocked_auth`,
`critical_command` and `agent_blocked`; the runner ignores any other.

**What every stop does**, in order, even when the agent can't help:

1. If the agent didn't write a checkpoint this iteration, the runner asks
   for one (one short `claude -p` turn, 3-minute cap, skipped when Claude
   can't run). If that fails too, it writes one itself from `state.json`,
   `runner.log`, the hook record and git.
2. Commits what is uncommitted as WIP and pushes `HEAD` to the current
   `NN` branch, else `sandbox/<id>/wip` (write-remote-safe rules; skipped
   without a GitHub token or for `blocked_auth` on GitHub, which leaves
   the commits in `out/wip.bundle`).
3. Copies the checkpoint to `checkpoint.md` and `checkpoints/NNN.md`.
4. Writes the final `state.json`, the scout status (`done` or `blocked`
   with the reason) and one push event: "Sandbox · blocked: needs AWS
   login".
5. Removes the pod, the squid container and the network. The run folder
   stays.

## Checkpoint format

`checkpoint.md`, written by the agent at the end of every iteration and on
stop. The next iteration and any resume start from it.

```markdown
+++
sandbox = "fix-retry-3f9a"
attempt = 1
iteration = 7
time = "2026-12-10T18:02:11Z"
stop_reason = "blocked_auth"          # absent while running
branch = "sandbox/fix-retry-3f9a/02-backoff"
head = "4be1c0d"
prs = [101, 102]
+++

## Done
- What is finished, one line each, with the commit or PR.

## In progress
- What the current branch holds and what state it is in.

## Blocked by
- The exact blocker and the evidence (command, error). Empty while running.

## Next
1. The first thing the next iteration should do.

## Learned
- Facts worth not rediscovering: commands that work, dead ends, where
  things live in the repo.
```

The runner validates it: the frontmatter parses, `branch` and `head` match
the pushed branch, and every heading is there. An invalid checkpoint counts
as not written.

## Run folder

`~/.local/state/beagle/sandbox/<id>/`. `<id>` is the plan's slug plus four
hex characters (`fix-retry-3f9a`), short because it appears in branch
names. A resume keeps the id and bumps `attempt`.

```text
~/.local/state/beagle/sandbox/<id>/
  plan.md              the plan as it was at `run` (mounted read-only)
  run.toml             id, plan path, repo, limits, attempt, versions (podman, image digest)
  state.json           runner state: status, round, turns, spend, started, stop_reason, exit_code, detail, pid
  stop.request         written by `beagle sandbox stop`; the runner ends the round and stops (`killed`)
  status.json          the runner's view: heartbeat, round, current scout task, last progress line, stop reason
  checkpoint.md        the latest valid checkpoint
  checkpoints/NNN.md   every checkpoint, by iteration
  out/                 rw as /sandbox/out: progress.jsonl, checkpoint.md draft, stop.json
  scout/               rw as /sandbox/scout: the sandbox's own scout project
  net/allow.txt        squid allowlist (ro mount); defaults + the plan's extra hosts
  net/block.txt        domains blocked live by `beagle sandbox net block`
  logs/round-NNN.jsonl       claude stream-json output, one file per round (iteration)
  logs/exec-stderr.log       stderr of every podman exec (clone, rounds, checks)
  logs/done-checks.log       the Done-when commands' output
  logs/proxy-access.log      squid access log
  logs/hook.jsonl            every policy-hook decision
  logs/runner.log            runner's own log
```

The folder is `0700`. It never holds a credential. In host-user mode
(`sandbox/tui/src/host.rs`, `deploy/host-user/setup.sh`) run folders live in
`/Users/Shared/beagle-sandbox/runs/<id>/` instead: the folder is group
`beaglesbx`, and an inherited ACL gives that group read and write past the
`0700`, so the runner (you) and podman's machine (`beaglesbx`) both reach it. The scout store gets a
project `sandbox-<id>`, mirrored from `scout/sandbox-<id>/` by the runner, so the
agent never writes to the real store.

## Plan file

Markdown with TOML frontmatter (`title`; optional `browser = true` to run
in the browser image, Playwright + headless Chromium on top of the base;
optional `model` and `effort`, passed to every `claude -p` as `--model`
and `--effort`; optional `branch_prefix` and `author`, see "Stacked draft
PRs" and "Identities")
and fixed `##` headings. `beagle sandbox plan new` writes the template;
`beagle sandbox plan check` fails on any missing or empty one, and on a
`browser` that isn't a boolean.

| Section | Holds |
|---|---|
| `## Goal` | One paragraph: what should exist when this is done |
| `## Repo` | `owner/name` and base branch; must be a repo the GitHub App is installed on, or that the login runs use can reach; optional `as <login>` picks a stored login other than the default |
| `## Context` | What the agent needs to know first: files, docs, prior PRs |
| `## Done when` | A checklist; each item a command whose exit code the runner can check (`cargo test -p foo`) or a statement the agent must verify and cite |
| `## May` | Extra allowed actions within the categories; `- AWS: s3, ec2 in us-east-1` gives the run read-only AWS keys and those endpoints (`s3-objects` also allows reading S3 object contents) |
| `## May not` | Extra limits on top of the forbidden list |
| `## Stop when` | Plan-specific stop conditions, each mapped to `agent_blocked` |
| `## PRs` | The intended stack: one line per PR, `NN-<slug>: what it holds`, optionally ending `-> branch <name>` for that PR's own branch |
| `## Network` | Extra hosts to allow beyond the defaults |
| `## Budget` | Wall clock (default 4h), iterations (default 30), estimated spend in USD (default 20), container memory and CPUs: clauses like `2h, 15 iterations, $10, 4g memory, 4 CPUs`; `plan check` fails one it can't read |
| `## Decisions` | Optional: answers given between attempts, one dated line each (`- 2026-12-11 (lead) Q: … A: …`); the round prompt tells the agent to follow them |

## Identities

Three identities, all personal, each minted on the host per run and injected
into `/run/creds`. Long-lived secrets stay in the macOS Keychain; IDs in docs
and code are placeholders.

**AWS.** A role `beagle-sandbox-readonly` in `<your-aws-account>`
(personal), from `sandbox/deploy/aws/readonly-role.yaml`: the
`ReadOnlyAccess` managed policy plus the explicit denies in the threat
table and `docs/aws-setup.md`. Only the IAM user `beagle-sandbox-assumer`
may assume it; that user's key is the one long-lived AWS secret, in the
Keychain (`beagle sandbox auth set-aws`). The runner calls `aws sts
assume-role` with that key in a cleared environment (every profile file is
`/dev/null`, so no other profile on the Mac can be used): session name
`sandbox-<id>`, at most 1 hour, the session tag `beagle-s3-objects=read`
only when the plan opts into object reads. The temporary keys go to each
iteration's `podman exec` as `--env NAME` (value in podman's environment,
never on disk or a command line), and are minted again before any
iteration that would start with under 15 minutes left. A failed assume is
`blocked_auth`. Only plans with an `AWS:` line in `## May` get any.
**SSO mode** (`via profile <name>` on that line) skips the role: on the
host, `aws configure export-credentials --profile <name> --format
process` in a cleared environment (only the user's AWS config file and SSO
cache readable, no shared credentials file, no metadata) yields the
login's short-term keys, which go in the same way and are exported again
under the same 15-minute margin. The profile is always named. Not logged
in or expired is `blocked_auth` with `aws sso login --profile <name>`,
caught by the `run`/`resume` preflight before anything starts; long-term
keys are refused. AWS can't down-scope those keys, so the profile's
permission set is the hard limit (use a read-only one); the proxy and the
hook are the same as for the role.

**GitHub.** A GitHub App `<your-sandbox-app>` installed on the test repos
only, with `contents: write`, `pull_requests: write`, `metadata: read` and
nothing else. Its private key lives in the Keychain. The runner signs a JWT,
asks for an installation token limited to the plan's one repo (valid 1
hour; refused and revoked if it comes back wider), and hands it to `gh`
(`GH_TOKEN`) and git (a credential helper set through `GIT_CONFIG_*`
environment variables that reads `GH_TOKEN`), all as `podman exec --env
NAME`: the token is in no file, not even `/run/creds`. It is re-minted
before any iteration that would start with under 15 minutes left. Commits
are authored as the app's bot user, `<slug>[bot]` with its noreply
address. The rulesets in the threat table make merge and default-branch
pushes impossible whatever the token can do. Setup, click by click:
`sandbox/docs/github-setup.md` (`beagle sandbox auth set-github`). **User
mode** instead runs `git` and `gh` as a named login from a stored
allow-list (the plan's `as <login>` in `## Repo`, else the default): the runner
takes `gh auth token --user <login>` (never the active account), checks it
with `gh api user`, and commits as that account's profile name and its
public email, or its noreply address when the profile shows none. The
token reaches every repo the login can, so the hook also keeps pushes on
`origin`, `gh` writes on the plan's repo, and the token unreadable:
`sandbox/docs/github-user.md` (`beagle sandbox auth set-github-user`).
In either mode a plan's `author = "Name <email>"` frontmatter replaces the
commit author and committer.

**Claude.** A long-lived subscription token from `claude setup-token`
(decided in task 11; not an API key). `beagle sandbox auth set-claude`
reads it from stdin with echo off and stores it in the Keychain (service
`beagle-sandbox.claude-oauth-token.v2`); `auth status` says whether it is
there and never prints it. Items are written and read through Apple's
`/usr/bin/security`, so every build of `beagle` (ad-hoc signed, a new app
to the Keychain each upgrade) reads them without a dialog; a call that
would wait on one (a locked Keychain) fails after 10 s, so a detached
runner can't hang (`sandbox/tui/src/auth/keychain.rs`). Each iteration's `podman exec` gets
`--env CLAUDE_CODE_OAUTH_TOKEN` (the name only) and the value in podman's
own process environment, which podman copies into the exec: the token is
not on any command line (`ps`), not in the container's stored config
(it is per exec, not on `podman run`), and not in the run folder or
`/run/creds`. `--secret` was rejected: it only works on `podman run`, and
podman's file driver keeps the value on the VM's disk. A missing or
unreadable token, or an auth error in the stream (an assistant message
with `error: authentication_failed`, a 401, "OAuth token has expired",
"Not logged in"), stops the run as `blocked_auth`.

There is no per-token bill, so `total_cost_usd` is Claude Code's estimate
at API prices. The budget caps three things and any one stops the run:
iterations and the estimated spend (`budget`), and wall clock (`timeout`).

## Stacked draft PRs

Branches are `sandbox/<id>/NN-<slug>`: `NN` is two digits from `01`, `slug`
comes from the plan's `## PRs` line. So that work PRs look like any other,
a plan can name its own: `branch_prefix = "feature/retry"` in the
frontmatter makes them `feature/retry/NN-<slug>`, and a line ending
`-> branch fix/retry-policy` puts that PR on exactly that branch (it wins
over the prefix). `plan check` refuses a named branch that is the base,
`main` or `master`, not a plain name, or used twice; the hook and `sbx-pr`
then push to those branches and `sandbox/<id>/…` only. `01` is based on the plan's base
branch; each later one is based on the one before, and its draft PR's base
is that branch, so each PR shows only its own change.

```text
main ◄─ sandbox/fix-retry-3f9a/01-extract-client   (draft #101, base main)
           ◄─ sandbox/fix-retry-3f9a/02-backoff      (draft #102, base 01-…)
                ◄─ sandbox/fix-retry-3f9a/03-docs    (draft #103, base 02-…)
```

The agent does this with `sbx-pr` (in the image, built from
`sandbox/lib/policy` like the hook), one plan line at a time:

- `sbx-pr start NN-slug` creates `sandbox/<id>/NN-slug` from the previous
  line's branch (the base for `01`), or checks it out if it exists.
- `sbx-pr open [NN-slug]` pushes it and opens a draft PR with `--base` the
  previous branch, titled `[NN/total] <scope>`. Every body has the plan's
  title, this PR's scope and the stack table (each PR linked, this one
  marked), and each `open` rewrites the table in every opened PR.
- `sbx-pr restack`, after an earlier branch changed, rebases each later
  branch onto the one before it (`git rebase --onto`, from the base commit
  it recorded) and pushes the moved branches with `--force-with-lease`. A
  conflict aborts the rebase and pushes nothing.

It records the stack in `out/stack.json`. It takes the sandbox id from the
container's PID 1 (which the runner started), not only from its own
environment, and the hook refuses commands that set `BEAGLE_SANDBOX_*`.
The work-in-progress branch at a stop is simply the current `NN` branch.
At every stop the runner reads `out/stack.json` (only this repo's PR URLs
and this sandbox's branches count) into `state.json` `stack` and the
checkpoint's `prs` (numbers) and `stack` (URLs), which the `done` push
reads for its PR count and first PR.

## Lifecycle

```text
 plan ──check──► run ──► [iteration] ──► checkpoint ──► done-when? ──yes──► stop(done)
                 ▲            │                            │ no
                 │            ▼                            ▼
                 │     stop condition? ──yes──► stop(reason): checkpoint, push WIP,
                 │                                notify, remove containers
                 │                                         │
                 └──────── resume <id> (attempt + 1) ◄─────┘
```

1. **Plan.** `beagle sandbox plan new` → edit → `beagle sandbox plan check`.
2. **Run.** `beagle sandbox run plan.md`: check the plan, create the run
   folder, start the machine if needed, mint credentials, create network,
   squid, pod and agent. Clone the repo into `/work` through the
   proxy. Create the scout project.
3. **Loop.** Each iteration: refresh credentials if needed, then
   `podman exec -u agent sbx-<id>-agent claude -p --output-format stream-json`
   with a prompt made of the plan, the latest checkpoint, the budget left
   and the sandbox rules. One iteration works one scout task. After it the
   runner validates the checkpoint, adds the cost, runs the done-when
   commands, and checks every stop condition.
4. **Stop.** As in [Stop reasons](#stop-reasons).
5. **Resume.** `beagle sandbox resume <id>` refuses a run that ended
   `done`, re-reads the plan from the run folder (or `--plan` for an edited
   one, same repo), mints fresh credentials, builds fresh containers, clones
   the repo and checks out the checkpoint's `branch` (from origin, or from
   `out/wip.bundle` when it was never pushed). Nothing else from the old
   containers survives. Rounds, spend and wall clock continue from what the
   earlier attempts used; an edited plan's Budget (`--plan`) or
   `--max-rounds N` makes room. It also refuses a run that is still running.

`beagle sandbox stop <id>` ends a run gracefully (`killed`); `ls` lists runs
and their state; `net <id>` shows the proxy log live and `net <id> block
<domain>` adds to `block.txt`, which squid's list helper rereads on the
next request: no restart, and no reconfigure (that denied requests in
flight).

## Open questions

1. ~~**Claude credential**~~: decided in task 11, the `setup-token`
   subscription token; spend is an estimate, so iterations and wall clock
   cap the run too.
2. ~~**Dedicated macOS user**~~: decided in task 8, podman through
   `sudo -n -H -u beaglesbx` (one rule: only the podman binary, only as that
   user; credential names cross via `env_keep`), run folders in
   `/Users/Shared/beagle-sandbox`, the machine sharing only that folder.
   Opt-in: `deploy/host-user/setup.sh`.
3. ~~**Restacking**~~: decided in task 18, `--force-with-lease` on the
   sandbox's own `sandbox/<id>/…` branches only (`sbx-pr restack`); plain
   `--force` stays forbidden everywhere.
4. **Tolerance for forbidden commands:** stop on the first one (this design)
   or allow one refusal per iteration before stopping.
5. **AWS host-side source:** decided (task 9): a dedicated IAM user key
   in the Keychain that can do nothing but assume the role.
6. **Domain allowlist defaults:** `*.amazonaws.com` is broad; narrow to STS
   and the plan's regions/services?
7. ~~**Runner home**~~: decided in task 13, its own tmux session
   (`run --detach`, as agentd starts its runs): no plist, survives the
   terminal closing, `tmux attach` shows it live. Not an agentd job type.
8. **Lid closed:** the runner relies on server mode keeping the Mac awake;
   confirm Podman's VM keeps running with the lid closed.
