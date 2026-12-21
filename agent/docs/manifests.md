# Writing manifests

The full reference for agentd manifests: every field, how jobs and steps
differ, declared parameters, and what a run sees in its environment. For a
first tour, start with the [README](../README.md).

The source of truth is `lib/core/src/manifest.rs` (the YAML shape) and
`lib/core/src/types.rs` (what each field means). Manifests are parsed with
`deny_unknown_fields`: a typo, or a field newer than the running daemon,
gets the file rejected.

## Where manifests live

```
~/.config/agentd/manifests/        the root ($AGENTD_MANIFESTS_DIR moves it)
  demo/                            a project — the directory name is its name
    project.yaml                   optional: kind: Project, description: …, feature: …
    fanout.yaml                    one agent per *.yaml / *.yml file
    report-claude.yaml
    prompts/report.md              anything else the agents point at
    scripts/fanout.sh
    jobs/fanout/job-purpose.md     every job's purpose file (see below)
```

Paths inside a manifest resolve relative to the manifest file, and `~`
expands. One bad file is reported and skipped; the rest still load.
`beagle agent apply` prints every problem as a `WARN` line and exits
non-zero when there were any.

`scripts/agentman` (bash, not shipped in `beagle`) is an optional helper
for people who keep projects in several repos: it registers manifest
roots and links their projects into the one root agentd reads.

## Agent fields

Only `kind`, `name`, `runner` and `workdir` are required.

| Field | Type / values | Default | What it does |
|---|---|---|---|
| `kind` | `Agent` | — | Required. (`project.yaml` uses `kind: Project`.) |
| `name` | string | — | Unique within the project; the run is `<project>/<name>`. |
| `runner` | `claude` \| `codex` \| `script` \| `sandbox` | — | `claude -p` headless, `codex exec`, a plain shell `command`, or one `beagle sandbox` run of the manifest's `plan:` ([below](#sandbox-steps)). |
| `workdir` | path | — | Where the run executes. |
| `prompt` | path | — | Model runners: a prompt file, or a directory whose `.md` files are joined in name order. |
| `command` | string | — | `script` runner: the shell command, run in `workdir`. |
| `model` | string | the CLI's default | Passed as `--model` / `-m`. `-m` / `--model` on the command line overrides it per run. |
| `schedule` | 5-field cron | manual only | When the daemon starts it on its own. |
| `timezone` | `utc` \| `local` | `utc` | The clock `schedule` is read in. `local` follows this Mac's clock, daylight saving included. |
| `timeout_minutes` | integer | `30` (`300` for `sandbox`) | Wall-clock limit; the daemon then kills the run as `timedout`. |
| `max_concurrent` | integer | unlimited | At most this many running runs of this agent; extras wait as `pending`. |
| `concurrency` | `forbid` \| `allow` | `forbid` | What a cron tick does while a previous run is still active: skip it, or start another. |
| `enabled` | bool | `true` | `false` keeps the agent loaded but never schedules it. |
| `feature` | a beagle tool id (`recap`, `tandem`, `standup`, `rca`, …) | the `project.yaml`'s `feature:`, else none | The tool this job belongs to. While `beagle features off <tool>` has it off, the daemon doesn't schedule it, leaves its queued runs waiting, and `-j` refuses it; `beagle features off <tool>` also waits for its live runs (or `--force`). A `runner: sandbox` agent belongs to `sandbox` as well. A name no beagle knows is never off. |
| `isolation` | `none` \| `worktree` | `none` | `worktree` runs in a fresh detached `git worktree` of `workdir`, cleaned up afterwards. |
| `env` | map | — | Extra environment variables for the run. |
| `env_file` | path | — | Dotenv-style file sourced before `env` — keeps secrets out of the manifest. |
| `database` | bool | `false` | A persistent per-agent SQLite file, exported as `$AGENTD_DB` (handy for pollers and dedup). |
| `params` | list | free-form | Declared job parameters; see below. |
| `entrypoint` | bool | inferred | Force "this is a job" (`true`) or "this is a step" (`false`); see below. |
| `triggers` | list of agent names | — | The agents (same project) this one may start. Drawn by the views; not enforced. |
| `noop_retention_minutes` | integer | — | Delete runs that succeeded without announcing anything this long after they finish (quiet poller ticks). The newest run is kept. |
| `notify` | `all` \| `failures` \| `off` | daemon's `--notify` (`all`) | macOS notifications for finished runs. `off` also stops the phone push for its failed runs (`docs/serve-push.md`, "agentd"). |
| `notify_icon`, `notify_icon_failure` | path | stock icons | Notification images (need `terminal-notifier`). |
| `allow_github_writes` | bool | `false` | Lift the GitHub write guard for this agent ([configuration.md](configuration.md#safety-rails)). |

Claude-only fields:

| Field | What it does |
|---|---|
| `allowed_tools` | `--allowedTools`: what the headless run may use without asking. Without it, a headless run can do very little. |
| `disallowed_tools` | `--disallowedTools`: deny wins, so this is how you say "all of git except push". |
| `append_system_prompt` | A file passed as `--append-system-prompt`. |
| `add_dirs` | Extra directories (`--add-dir`). |
| `mcp_config` | Pin the run to the MCP servers in this JSON file (`--mcp-config` + `--strict-mcp-config`); every other configured server is ignored. |
| `requires_mcp` | MCP server names (as `claude mcp get <name>` knows them) that must be connected before `-j` queues a run. A server that needs sign-in is refused up front with the fix. |

Sandbox-only: `plan:` (required), see [Sandbox steps](#sandbox-steps).
`prompt` is optional there.

Codex-only: `sandbox: read-only | workspace-write` (default off) passes
`--sandbox`. `workspace-write` limits writes to the workdir and the run's
data dir and blocks the network.

## Jobs, steps and `job-purpose.md`

A **job** is something a person or the clock starts. A **step** is an
agent another agent triggers (`$AGENTD_CTL run <project>/<agent> --parent
$AGENTD_RUN_ID`). An agent counts as a job when it is scheduled, declares
`entrypoint: true`, or no sibling lists it in `triggers` (unless it says
`entrypoint: false`).

Every job needs `<project>/jobs/<job>/job-purpose.md`, or it **does not
load** (`apply` reports it). Steps need none — their job's file covers
them. Sections:

```markdown
# <project>/<job>
## How it starts
## Steps
## Where things live
## Known failure modes
## Rules a repair must keep
## Verify a fix
```

agentd puts the opening sections (what the job is for, how it starts, its
steps) at the top of every model step's prompt, with the path to the whole
file; scripts get the path as `$AGENTD_JOB_PURPOSE`. Real examples:
[`../examples/demo/jobs/`](../examples/demo/jobs/).

## Parameters

```yaml
params:
  - name: ticket
    required: true
    description: Tracker key, e.g. ABC-123
  - name: depth
    default: "2"
```

With no `params:` block, any `-p` is passed through unchecked. Once a job
declares params the set is closed: `beagle agent -j <job>` refuses a run
that is missing a required one or names one it does not declare, and says
what to pass. `beagle agent get jobs` lists each job's params.

```sh
beagle agent -j triage -p ticket=ABC-123,depth=3   # comma-separate, or repeat -p
beagle agent -j triage -p ticket=ABC-123 -m opus   # override the model once
```

Each param reaches the run as `AGENTD_PARAM_<NAME>` (upper-cased,
non-alphanumerics become `_`). `beagle agent run <project>/<agent>
--param K=V` skips the declared-params check; it is what scripts use to
start steps.

## What a run sees

| Variable | Value |
|---|---|
| `AGENTD_RUN_ID`, `AGENTD_PROJECT`, `AGENTD_AGENT` | Who this run is. |
| `AGENTD_ROOT_RUN_ID` | The first run of the chain. |
| `AGENTD_DATA_DIR` | This run's data directory — the handover to the steps it starts. |
| `AGENTD_PARENT_RUN_ID`, `AGENTD_PARENT_DATA_DIR` | Set when started with `--parent`: read the parent's handover here. |
| `AGENTD_PARAM_<NAME>` | One per param. |
| `AGENTD_DB` | With `database: true`. |
| `AGENTD_CTL` | The control command from the daemon's own install (`<beagle> agent`). Start steps with `$AGENTD_CTL run …`, never a hard-coded `agentctl`. |
| `AGENTD_JOB_PURPOSE` | The job's `job-purpose.md`. |
| `AGENTD_LOG_SH` | A small shell logger: `. "$AGENTD_LOG_SH"`, then `log_info`, `log_step`, `log_ok`, `log_warn`, `log_error`. |

Plus the manifest's `env_file` and `env`, and `~/.cargo/bin` and
`~/.local/bin` ahead of the daemon's `PATH`. The variables above, `env:`
and params are handed over through a private file the run sources and
deletes, so they never appear on a command line `ps` can show.

### The run's GitHub account

When your GitHub account mapping
([configuration.md](configuration.md#the-github-account-mapping-githubtoml))
covers the repo a run is about, the whole run is signed in as that repo's
account: agentd exports `GH_TOKEN` (from `gh auth token --user <login>`) in
the same private file, so every `gh` call, and git over HTTPS when gh is
git's credential helper (`gh auth setup-git`), uses it. No manifest names
an account. The repo is, first found:

1. the first param naming one (`https://github.com/acme/widgets/pull/12`,
   `acme/widgets#12` or `acme/widgets`), the manifest's declared params
   first, then the rest;
2. for a run started with `--parent` and no repo of its own, the parent's
   account (the `github-account` file in its data dir);
3. the workdir's `origin` remote, when it is on github.com.

The run's data dir gets `github-account` (the login only, never the
token) for the runs it starts, and its events one line,
`github: acme-bot (org for acme/widgets)`. A manifest that sets
`GH_TOKEN` (or `GITHUB_TOKEN`) through `env:` or `env_file:` keeps it.
No repo, no mapping file, no match, or no token from gh: no `GH_TOKEN`,
so gh's own account, as before; any failure is one line in the events and
never fails the run. The gh write guard is the same whichever account
the run uses.

## Building a DAG

Branching lives in plain code. A `script` agent decides what happens
next and starts the next steps itself:

```sh
# examples/demo/scripts/fanout.sh (abridged)
df -h / | tail -1 > "$AGENTD_DATA_DIR/finding.txt"
${AGENTD_CTL:-agentctl} run demo/report-claude --parent "$AGENTD_RUN_ID"
${AGENTD_CTL:-agentctl} run demo/report-codex  --parent "$AGENTD_RUN_ID"
```

The children read `$AGENTD_PARENT_DATA_DIR/finding.txt`. `--parent`
records the lineage, which is what the dashboard and Agentdesk draw, and
what `resume` uses to re-run a failed step in place. Declare
`triggers: [report-claude, report-codex]` on the parent (or
`entrypoint: false` on the children) so the views know the shape before
anything has run.

## Sandbox steps

`runner: sandbox` runs the step as one [`beagle sandbox`](../../sandbox/README.md)
run: Claude in a locked container with its own short-lived credentials,
a proxy allowlist and nothing of yours mounted, instead of `claude -p` on
this Mac as you. It is still an agentd run, in a tmux session, so `top`,
`logs`, `kill`, `errors`, `resume`, timeouts and pushes work as for any
step. Use it for steps that change code in one repo and open draft PRs.

```yaml
kind: Agent
name: fix
runner: sandbox
workdir: ~
prompt: prompts/fix.md          # optional: goes into the plan's Context
params:
  - name: repo
    required: true
  - name: ticket
    required: true
plan:
  repo: "{{repo}}"              # owner/name, or a {{param}}
  base: main                    # default main
  goal: Fix {{ticket}}; the client retries 502, 503 and 504 with backoff.
  context: ["Tests use the fake server in tests/support/."]
  done_when: ["`cargo test -p widgets-client`", "docs/http.md describes the retries"]
  may_not: ["Add new dependencies"]
  stop_when: ["The fix needs a breaking API change"]
  prs: ["01-retry: retry with backoff and jitter, with a test"]
  network: [docs.rs]            # beyond the sandbox's defaults
  budget: 2h, 15 iterations, $10   # default: the sandbox's
  toolchains: [rust]            # also browser: true, effort: high
  inputs: [context.md]          # files from the step before
  # Optional: login, branch_prefix, author, a PR's own branch (below).
```

At spawn, agentd writes `<data dir>/plan.md` from `plan:` (the sections of
[a sandbox plan](../../sandbox/README.md#write-a-plan); empty `may`,
`may_not` and `stop_when` become "nothing extra"), with every `{{name}}`
filled from the run's params (or a declared param's `default`), and runs
`beagle sandbox run <plan>` in the foreground. The run's `model` (or
`--model`) becomes the plan's model. `## Context` lists the step, its
params and `context:`, then the step's `prompt` and each `inputs:` file,
fenced. An input is a file name in the parent run's data dir, at most
64 KiB (256 KiB in all): this is how tracker or MCP data a host step
fetched reaches the box, which has no MCP servers and no tokens for them.
A missing param or input fails the run before anything starts, with an
`ERROR sandbox:` line saying which.
`title` (default: the agent's name) is the sandbox id's slug, so agentd
writes it as a plan name: lowercased, every other run of characters one
`-`, cut to 40 characters on a `-` (`Sandbox pilot {{stamp}}` becomes
`sandbox-pilot-<stamp>`, or `sandbox-pilot` when the stamp is too long).

A resumed sandbox step (`beagle agent resume`) continues the same sandbox
run, whose spend and rounds add up across attempts; agentd records only
what this attempt added, so a job's cost totals count each attempt once.

How the work looks on GitHub, all optional (each may use a `{{param}}`):

```yaml
plan:
  login: your-login             # a stored login: `## Repo` ends `, as your-login`
  branch_prefix: fix/{{ticket}} # branches fix/{{ticket}}/NN-slug, not sandbox/<id>/NN-slug
  author: Your Name <you@example.com>   # commit author; default: the login's profile
  prs:
    - "01-retry: retry with backoff"                    # on the prefix's branch
    - {pr: "02-docs: document it", branch: docs/retry}  # exactly docs/retry
```

`login:` names one of the logins stored with
`beagle sandbox auth set-github-user`; without it the run uses the
sandbox's default login (or its App). A branch is never the base, `main`
or `master`, and no two PRs share one. These become the plan's `as <login>`,
`branch_prefix` and `author` frontmatter, and `-> branch <name>` on its
`## PRs` lines ([the sandbox's README](../../sandbox/README.md#the-draft-pr-stack)).
agentd checks their shape when the manifest loads; `beagle sandbox plan
check` has the final word when the run starts.

[`examples/sandboxed`](../examples/sandboxed/) is a whole job built this
way: a host script writes `context.md`, then a sandbox step reads it as an
input (`beagle agent examples install sandboxed`).

The sandbox's first line, `sandbox <id>: <run folder>`, links the run:
`<data dir>/sandbox-run` holds the id and `<data dir>/sandbox` points at
the run folder (`state.json`, `checkpoint.md`, `out/`, `logs/`). How it
ends:

| Sandbox exit | Reason | agentd state |
|---|---|---|
| 0 | `done` | `succeeded`; the `triggers` are queued as children with the same params |
| 10, 11, 12, 14, 15 | `blocked_auth`, `critical_command`, `budget`, `no_progress`, `agent_blocked` | `failed` |
| 13 | `timeout` | `timedout` |
| 16 | `killed` (`beagle sandbox stop`) | `killed` |
| 1 | it could not start | `failed` |

Anything but `done` adds one `ERROR sandbox: stopped <reason> (exit N),
run <id>: <detail> — next: <what to do>` line, so `beagle agent errors`
groups stops by reason. Every run gets `result.md` (reason, the run, the
draft PRs) and, unless the step wrote one, `notify.txt` (the banner and
phone headline: "Sandbox done: 2 draft PRs", "Sandbox stopped budget: …").
The sandbox's spend and rounds become the run's cost and turns.

`beagle agent resume <run>` on a sandbox step whose run reached the
sandbox runs `beagle sandbox resume <id> --plan <new plan>`: the same
sandbox run continues from its checkpoint and branch, with the plan
rewritten from the manifest as it is now. So raise `plan.budget`, or
answer an `agent_blocked` question in `context:`, then resume. Set
`timeout_minutes` above the plan's wall clock (`300` by default, for the
sandbox's default 4h); agentd's timeout stops the sandbox, which still
checkpoints and pushes its work.

