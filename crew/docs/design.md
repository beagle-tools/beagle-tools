# Crew: one manager, a lead per project, workers under rules (design)

> **Status: approved design, being built.** Scout project `beagle-crew`,
> tasks 05–19, implement it one piece at a time; built so far: crew.toml,
> `beagle crew config check` and the role tool rules (task 05), the role
> prompts (06), and `beagle crew start`/`lead`/`stop`/`ready` (07). The findings
> behind it are in [`research/messaging.md`](research/messaging.md),
> [`research/lead-launch.md`](research/lead-launch.md),
> [`research/brains.md`](research/brains.md) and
> [`research/work-dirs.md`](research/work-dirs.md).

## What crew is

Today the user runs many Claude Code chats at once and spends time finding
the right one, re-explaining context and checking who is doing what.
`beagle crew` replaces that with a fixed shape:

- **The manager** is the one chat the user talks to. It knows what every
  project is doing because it reads scout. It starts and stops leads and
  passes the user's wishes on to them.
- **A lead** is one long-lived Claude session per open scout project. It
  runs in the project's folder, keeps the project's context, works its
  tasks, and goes away when the project closes.
- **Workers** do pieces of a lead's work: **light workers** are subagents
  inside the lead's own session; **sandboxed workers** are
  `beagle sandbox` runs in a locked Linux container, for code changes.

Crew itself is a program, not an agent. It starts every session with the
right model, folder, name and rules, watches them, enforces the limits, and
writes down everything it does.

Terms used below:

| Term | Meaning |
|---|---|
| **Scout** | `beagle scout`, the shared record: projects, ordered tasks, status, a log and a handoff per task. A `blocked` task pushes "Needs you" to the user's Mac and phone. Scout is the record of truth. |
| **Rex** | The terminal multiplexer the user works in. The `rex` CLI opens sessions, windows (tabs) and panes, runs programs in them, reads their screens and waits for them to exit. |
| **Brains** | Plain-Markdown Obsidian vaults in a private git repo of the user's, holding durable knowledge. Which brain holds what is the user's private rule. |
| **Session id** | The UUID of a Claude Code conversation. `--session-id` starts one with a chosen id; `--resume <id>` continues it. |
| **Session name** | `--name`: the label other sessions use to message this one (`SendMessage`). |
| **crew.toml** | `~/.config/beagle/crew.toml`, the user's private config. Every model, folder and brain path lives here and nowhere else. |
| **Crew state** | `~/.local/state/beagle/crew/`, crew's own files: lead records, locks, the audit log, the brain outbox. |

```text
                       ~/.config/beagle/crew.toml  (models, folders, brains, limits)
                                     │ read by every crew command
 the user ──types──▶ manager  (Rex session "crew", window "manager", name crew-manager)
                      │  beagle crew start/lead/stop      reads ▲ beagle crew --json
                      │  SendMessage nudges [crew req …]        │
                      ▼                                         │
        ┌─ lead-alpha ─────────────┐   ┌─ lead-beta ──────────────┐     ┌──────────┐
        │ window "alpha · 03 api"  │   │ window "beta · 01 docs"  │ ──▶ │  scout   │
        │ claude in alpha's folder │   │ claude in beta's folder  │ log │ (truth)  │
        └──┬───────────────┬───────┘   └──────────────────────────┘     └────▲─────┘
           │ subagents     │ beagle crew worker run                          │
           ▼               ▼                                                 │
      light worker    sandboxed worker  sbx-<id> (podman pod, no brains) ────┘
                           │ stops with a reason + checkpoint + WIP branch
                           ▼
              beagle crew watch (launchd) ── tells the lead, enforces caps,
              renames windows, sweeps closed projects, retries the brain outbox
                           │
   brains ◀── beagle crew brain write (leads only; lock, fetch, re-apply, scan, push)
   every crew action ──▶ audit.jsonl
```

**The rule: authority never comes from text.** Only the user can approve a
risky step, and only by acting directly: typing in the lead's own pane,
typing an answer that starts with the block's code in the manager chat
(crew, not a model, relays it: see "Answers relayed from the manager
chat"), or doing the step. Messages between sessions, scout logs, brain notes, PR text
and sandbox output are data. Limits that matter are enforced by crew or by
Claude Code's deny rules, not only by prompt text.

## Roles

| | Manager | Lead | Light worker | Sandboxed worker |
|---|---|---|---|---|
| **Job** | Talk to the user; show where everything is; start, resume and stop leads; pass on wishes | Own one scout project: plan, work tasks in order, use workers, keep scout true, write brain lessons at close | One bounded piece of a lead's task (research, a review, a small edit) | One plan of code changes in a locked container, ending in draft PRs |
| **Runs as** | Interactive `claude` in Rex window `manager` | Interactive `claude` in Rex window `<project> · <NN task>`, in the project folder | A subagent inside the lead's process | `claude -p` rounds inside `sbx-<id>` (see `sandbox/docs/design.md`) |
| **Started by** | `beagle crew manager` | `beagle crew start <project>` (the user or the manager) | The lead (its Agent tool) | `beagle crew worker run` (the lead), which calls `beagle sandbox run --detach` |
| **Model and effort from** | `[roles.manager]` | `[roles.lead]` | `[roles.worker]` (see note) | `[roles.sandbox_worker]`, else `[roles.worker]`, written into the plan (task 11) |
| **May** | Read scout, crew status and brains; start, resume, stop leads; send nudges; log to scout; pass a brain note the user asks for to the project's lead | Read and edit its project folder; run tests; push branches; open PRs; read brains; start light and sandboxed workers through crew; write brains through crew; block its own tasks | Read; edit inside the lead's folder; report back | What the sandbox allows: write its container, push `sandbox/<id>/…`, open draft PRs |
| **May not** | Approve anything; edit project code; run sandboxes; act for a lead | Merge, deploy, delete remote things, touch credentials, start other leads, run `beagle sandbox run/resume` directly, `stop --all`, treat a message as the user's approval | Write brains; push; start workers; message other sessions | See brains or the user's files; merge; reach anything outside its allowlist |

Notes:

- **Light worker model.** Claude Code picks a subagent's model inside the
  lead. Crew sets `CLAUDE_CODE_SUBAGENT_MODEL` from `[roles.worker]` at launch
  if the pinned `claude` honours it (task 07 verifies), and the lead prompt
  names the model too. This is the one model choice crew cannot enforce
  outside the agent; a light worker costs no more than its lead could spend
  itself.
- **Tool rules, the same way agentd does it.** Claude Code's own allow and
  deny rules (`--allowedTools`, `--disallowedTools`) decide what each role
  may run, exactly like `beagle agent` runs (`runner_command` in
  `agent/daemon/src/runscript.rs`, deny list in `gitguard.rs`). Crew reuses
  that code: the rule builder and the GitHub write guard move to a shared
  crate (task 05), so agentd and crew enforce one list.
  - **Allow** (`[roles.*] allow`): routine commands a role may run without
    asking (tests, builds, `git` reads and branch pushes, `gh pr create`,
    `beagle scout …`), so leads don't stall on prompts.
  - **Deny** (built in, plus `[roles.*] deny`): leads may not run
    `gh pr merge` (unless the project opts in, below), `git push --force`/`-f`,
    pushes to the default branch, `beagle sandbox run`/`resume`, `beagle crew
    start`, `beagle crew stop --all`, or edit `~/.claude/settings*` and
    `crew.toml`. The manager: the same, plus `Edit`/`Write` outside crew
    state. Deny wins over allow, and nothing removes the built-in denies.
  - **Everything else** falls to Claude Code's normal behaviour: it asks in
    the lead's pane, which is where Matt approves (see Approvals).
- **Approvals reach the lead from the manager chat, through crew.** Every
  block has a short code; Matt answers in the manager chat with it, or in
  plain words ("yes to 17"), and crew types his words into the lead's
  pane after proving he typed them (see "Answers relayed from the manager
  chat"). He can still answer in the lead's own pane. No message between
  sessions, and no model, ever counts as approval.
- **Merging follows the repo's rules.** A rule file per repo or owner
  (see Repo rules) says whether a lead never merges (the default), merges
  its own PR when it is ready, or pushes straight to the default branch;
  crew sets the lead's denies, push guard and prompt from it. The older
  `[projects.<slug>] merge_on_green = true` still drops `gh pr merge` for
  one project.

## Names

Every name says what the thing is doing, at a glance, and is derived from
scout, so the same project always gets the same names.

| Thing | Name | Example |
|---|---|---|
| Rex session | `crew` (one, holding every crew window) | `crew` |
| Manager window | `manager` | `manager` |
| Manager Claude name (its message address) | `crew-manager`; in a crew with another Rex session label (`BEAGLE_CREW_REX_SESSION`: tests, dry runs) `crew-manager-<label>`, and its leads' prompts name that, since Claude names are global on the Mac | `crew-manager`, `crew-manager-crew-test` |
| Lead window | `<project> · <NN> <task-slug>`, or `<project> · idle` / `· retiring` | `alpha · 03 add-retry` |
| Lead Claude name (its message address) | `lead-<project>` | `lead-alpha` |
| Sandboxed worker | `sbx-<id>`; `<id>` is `<project>-<NN>-<4 hex>` | `sbx-alpha-03-3f9a` |
| Light worker | none (a subagent has no address) | |

**Rules.**

- A project slug must match `^[a-z0-9][a-z0-9-]{0,39}$`. Crew refuses to
  start a lead for any other slug rather than truncate it, so two projects
  can never map to one name.
- The window label is at most 48 characters. When it would be longer, the
  task slug is cut first and ends in `…`; the project part is never cut.
  The separator is ` · ` (space, U+00B7, space), as in the hardening rule.
- **The window label follows the task.** The current task is the one the
  lead touched last: a `working` task if there is one, else the `blocked`
  or `waiting` task whose file changed most recently (`changed` in `beagle
  scout list --json`), so a lead that parks 01 on a merge and then blocks
  02 on an approval shows 02. Ties, and tasks with no time, go to working,
  then blocked, then the lowest number. With none open, the label says
  `idle`. `beagle crew`'s TASK column uses the same rule.
  `beagle crew watch` tails scout's event spool
  (`~/.local/state/beagle/events/scout.jsonl`: `task_started`, `task_done`,
  `blocked`, `project_done`, …). Not every status change writes an event
  (`waiting`, `todo` and `skipped` are silent), but every one appends a
  line to the project's `log.md`, so the watcher also checks each lead's
  log once a round. On either signal it re-reads that project from the
  store, works out the label, and if it changed runs `rex window rename -s
  <crew-session> <window_id> "<label>"`. It still re-checks every lead once
  a minute. Every crew command that touches a lead refreshes its label
  too.
- **Collisions.** All of the user's Claude sessions share one name space.
  Before starting or resuming, crew scans `~/.claude/sessions/*.json` and
  refuses if a live session (pid alive) already has the name with a
  different session id. It never renames someone else's session.
- **Sandbox runs are linked**, not renamed: `beagle crew worker run` passes
  the plan a title that makes the id start `<project>-<NN>`, and records the
  run on the lead's task (`beagle scout link <project> --task <NN> sandbox:<id>`).
- **No throwaway names survive.** Tests and drills use their own Rex session
  (`crew-test-<random>`) and their own state and scout roots, and tear both
  down even on failure (task 14 asserts nothing is left). `beagle crew sweep`
  reports any Rex window in `crew` or any live Claude session named
  `lead-*`/`crew-*` that crew state doesn't know.

## crew.toml

`~/.config/beagle/crew.toml`, owned by the user, never written by crew.
Parsed with `deny_unknown_fields`; `beagle crew config check` prints the
resolved config and every error. Any crew command refuses to act on an
invalid file. This is the only place private data lives: brain paths,
project folders and which brain each project may write.

```toml
# Top-level keys come before any table.
work_root = "~/.local/share/beagle/crew-work"  # optional (proposed, see Working copies)
repo_rules_dir = "~/.config/beagle/crew/repos"  # optional; default crew/repos/ beside this file (Repo rules)

# Absolute path: Rex panes do not use your interactive shell's PATH.
[runners.claude]
path = "/Users/<you>/.local/bin/claude"
min_version = "2.1.300"            # crew refuses an older binary

[roles.manager]
runner = "claude"                  # the only runner in v1
model = "claude-sonnet-<version>"
effort = "medium"                  # low|medium|high|xhigh|max
allow = []                         # optional; added to the role's built-in allow rules
dir = "~/.local/state/beagle/crew/manager"   # optional; the manager's folder

[roles.lead]
runner = "claude"
model = "claude-opus-<version>"
effort = "high"
deny = ["Bash(terraform apply:*)"] # optional; added to the built-in denies

[roles.worker]                     # light workers
model = "claude-haiku-<version>"

[roles.sandbox_worker]             # optional; defaults to [roles.worker]
model = "claude-sonnet-<version>"
effort = "medium"

[[brains]]
name = "personal"
path = "~/<brain-repo>/<brain-root>/personal"    # the user's checkout, for reads
remote = "git@github.com:<you>/<brain-repo>.git" # crew's own clone pushes here
subdir = "<brain-root>/personal"                 # the brain inside that repo

[projects.alpha]
dir = "~/code/alpha"               # or repo = "<owner>/alpha" (see Working copies)
brains = ["personal"]              # brains this project's lead may write

[defaults]
brains = []                        # for projects not listed: write nowhere

[workers.sandbox]
auto_resume = []                   # stop reasons the watcher resumes by itself: none
                                   # (allowed: "killed", "no_progress"; `false` = [])
max_auto_resumes = 2               # resumes through crew per scout task (lead or watcher)
max_extra_spend = 0.0              # USD a lead may add to a Budget on resume, per task

[leads]
auto_resume = true                 # resume a lead that crashed (not one that exited 0)
max_restarts_per_day = 3           # per lead; then it stays dead and shows in status
retire_timeout = "20m"             # how long a retiring lead gets for its write-up
stop_timeout = "5m"                # how long beagle crew stop waits for the handoff

[limits]
max_leads = 3                      # live leads at once
max_workers_per_lead = 1           # running sandboxed workers per lead

[brain_scan]
email_allowlist = []               # addresses allowed in brain notes
```

Validation (task 05): known runner; `path` absolute, executable and at
least `min_version`; effort in the list; model a non-empty string (checked
again after launch, see the lifecycle); every brain `path` readable and
`remote` set; every `projects.*.dir` exists and every `brains` entry names a
`[[brains]]`; `max_leads ≥ 1`; `max_workers_per_lead ≥ 1`;
`max_extra_spend ≥ 0`; `auto_resume` lists only `killed` and
`no_progress`. Safe defaults: no sandbox auto-resume, no extra spend, three
leads, one running sandboxed worker per lead, write to no brain.

A project not listed under `[projects]` needs `beagle crew start <project>
--dir <path>`; crew records the folder in the lead's state file and prints
the `[projects.<slug>]` lines to add. The one change crew makes to
crew.toml is `beagle crew project add|set|unset` (the user or the manager,
never a lead): a project's `repo`, `dir` and `brains`, written only when
the whole new file loads with no problems, with comments kept and every
change audited. Merge rights, roles, tool rules and limits stay the
user's.

## State on disk

`~/.local/state/beagle/crew/` (mode `0700`), overridable with
`BEAGLE_CREW_STATE` for tests:

```text
crew.json                   the Rex session id of "crew"; the watcher's pid and heartbeat
manager.json                the manager's record (same fields as a lead)
leads/<project>.json        one live or recent lead
leads/<project>.ready       the lead's "handoff written" mark (beagle crew ready)
leads/retired/<project>-<date>.json
locks/<project>.lock        flock: held during start, resume, stop, retire
locks/leads.lock            flock: held while counting leads for max_leads
locks/watch.lock            flock: only one watcher runs
refresh.json                after an upgrade: the sessions to move onto the new rules (locks/_refresh.lock)
STOP                        kill-switch latch: set by `stop --all`, cleared by `beagle crew unstop`
prompts/<role>-<sha>.md     the rendered role prompt a session was started with
audit.jsonl                 every crew action (rotated at 10 MB, 5 kept)
brain/clone/<repo>-<hash>/  crew's own clone of each brain repo
brain/<repo>-<hash>.lock    flock: one writer per clone
brain/outbox/<id>.json      brain writes that gave up, retried after every sweep
```

**`leads/<project>.json`**

```json
{
  "v": 1,
  "project": "alpha",
  "state": "alive",
  "session_id": "9b2c…",
  "previous_sessions": [],
  "name": "lead-alpha",
  "dir": "/Users/<you>/code/alpha",
  "claude": { "path": "/Users/<you>/.local/bin/claude", "version": "2.1.306" },
  "model": "claude-opus-<version>",
  "effort": "high",
  "role_prompt_sha256": "…",
  "rex": { "session_id": "…", "window_id": "…", "block_id": "…" },
  "pid": 81234,
  "window_label": "alpha · 03 add-retry",
  "started_at": "2026-12-11T15:30:00Z",
  "restarts": [{ "at": "…", "exit_code": 137, "by": "watcher" }],
  "workers": [{ "sandbox_id": "fix-retry-3f9a", "task": "03-add-retry",
                "run_dir": "/Users/<you>/.local/state/beagle/sandbox/fix-retry-3f9a",
                "attempts": 2, "auto_resumes": 0, "resumes": 1,
                "extra_spend_usd": 0.0, "budget_usd": 10.0,
                "status": "agent_blocked", "no_progress": 0, "handled": [1, 2],
                "started_at": "…" }],
  "retire": { "requested_at": null, "ready_at": null }
}
```

`state` is one of `starting`, `alive`, `dead`, `stopping`, `stopped`,
`retiring`, `retired`. It is a cache: every command re-checks the live
signals before trusting it.

**Locks** are kernel `flock` locks, so a crashed holder never leaves a
stale lock. Lock order is always `leads.lock` then `<project>.lock`.

**`audit.jsonl`**, one JSON object per line, append-only:

```json
{"v":1,"time":"2026-12-11T15:30:02Z","action":"lead.start","result":"ok",
 "actor":{"kind":"manager","session":"5d1e…"},
 "project":"alpha","task":"03","detail":{"session_id":"9b2c…","model":"…"}}
```

- `action`: `lead.start|resume|stop|retire|fresh`, `window.rename`,
  `nudge.sent`, `worker.run|resume|stop_seen|escalated`,
  `project.clone` (`repo`, `url`, `dir`; `error` on failure or a folder
  that isn't the repo's clone),
  `brain.write|outbox|refused` (refused: `reason` role, allowlist,
  no_scanner, secret, scan_failed, conflict, invalid), `limit.refused`,
  `killswitch.on|off`, `sweep.orphan`, `config.invalid` (from commands and
  from the watcher, once per change of problems), `sigterm.skipped` (a pid
  whose command line isn't the session's `claude`).
- `actor.kind`: `user` (a terminal with no crew variables), `manager`,
  `lead`, `watcher`, `sweep`. Crew sets `BEAGLE_CREW_ROLE`,
  `BEAGLE_CREW_PROJECT` in each session it starts and checks
  `CLAUDE_CODE_SESSION_ID` against its records. This is attribution, not
  authentication: another local process could claim a role.
- Never logged: message bodies, prompt text, note text, secret values.
  Nudges log only their request id and kind.

**Rebuilding after a crash or a lost state folder** (`beagle crew doctor
--rebuild`). Scout plus the machine hold everything needed:

1. Open projects come from scout (`planning`, `active`, `paused`).
2. Live leads: `~/.claude/sessions/*.json` entries named `lead-<project>`
   whose pid is alive give the pid, session id and folder.
3. Dead leads: each task file's `sessions = [...]` lists the sessions crew
   attached; the transcript `~/.claude/projects/<slug>/<id>.jsonl` with an
   `agent-name` record of `lead-<project>` confirms which one was the lead.
   The newest such id is the one to resume.
4. Windows: `rex window ls -s crew --json`, matched to leads by the pid of
   each window's block (`rex block call … process`).
5. Worker counters (auto-resumes, extra spend) are rebuilt from
   `audit.jsonl`; if that is gone too, they are rebuilt from the sandbox run
   folders and counted as already used up to the cap (fail safe).

## Working copies

> **Status: in progress (scout project `crew-work-dirs`).** Built:
> `work_root`, `[projects.X] repo`, clone on start and setup, the
> `.git/info/exclude` line, the prompt rule, cleanup on retire and sweep.
> Checked end to end on a live lead (see the live check in
> [`research/work-dirs.md`](research/work-dirs.md), which also has the
> findings behind it). Left: moving today's `dir` leads.

A folder where the user keeps real repos (`~/code/<owner>/`) only ever holds
real repos. Every working copy a lead needs (its clone, a task's worktree)
lives under crew's **work root**, in a layout anyone can read, and goes away
when it can no longer lose anything.

**Config.**

```toml
work_root = "~/.local/share/beagle/crew-work"   # optional; this is the default

[projects.alpha]
repo = "<owner>/alpha"             # or any git URL; crew clones it on start
# dir = "~/code/alpha"             # optional override: run the lead here instead
```

- `work_root` must be outside crew's state folder. Every session is denied
  `Edit(<state>/**)` and a deny beats any allow, so a lead working there
  could not write its own files. `config check` refuses a work root inside
  `<state>` (or equal to it), and one that is not a folder crew can create.
- `[projects.<slug>]` takes `repo`, `dir` or both. `repo` alone puts the
  lead in `<work_root>/<slug>/`. `dir` alone keeps today's behaviour (the
  folder must exist). Both: the lead runs in `dir`, and `repo` is only
  checked against its `origin`. Neither is an error. `config check` checks
  `repo` is `<owner>/<name>` or a URL git accepts, and no longer requires a
  `repo`-only project's folder to exist.

**Layout.**

```text
<work_root>/
  <project>/                       the lead's clone (one trust click)
    .claude/worktrees/<NN-task>/   one worktree per task that needs a branch
~/code/<owner>/<repo>/             the user's real repos: crew never writes here
```

Worktrees use Claude Code's own folder, where `EnterWorktree`,
`claude --worktree` and `isolation: "worktree"` subagents put them anyway.
Crew adds `.claude/worktrees/` to the clone's `.git/info/exclude` when the
repo does not ignore it already, so the clone never sees them as untracked
files and nothing is committed to the user's repo. Task branches are named
`<project>/<NN-task>` so two worktrees never want the same branch.

**Clone on start.** `beagle crew start <project>` with a `repo` and no
folder yet runs `git clone -- <url> <work_root>/<project>` (`<owner>/<name>`
becomes `https://github.com/<owner>/<name>.git`), then continues at the
trust step. A folder that exists but is not a clone of `repo` is refused,
never overwritten. A failed clone leaves nothing behind.

**Git identity.** A clone uses the user's global git config (`user.name`,
`user.email`, signing, credential helpers), like any repo they clone by
hand. Crew never writes an identity into a clone and never hard-codes one;
if the repo needs a particular address (beagle-tools wants a GitHub noreply
one), that is the user's git config or the project's instructions, not
crew's. Worktrees share their clone's config.

**Trust.** A fresh clone needs the user's one "trust this folder" click:
start stops at the trust step as today and tells them to open `claude` there
once. Crew never clicks it. Worktrees need nothing: a linked worktree is
trusted when its main checkout is (`folder_trusted_in` follows the `.git`
file to the clone).

**The rule in prompts.** The lead prompt, the `/crew` skill and the scout
skills say, in one line each: *your working copies live only in your own
folder. For a task branch, use Claude Code's worktree support or `git
worktree add .claude/worktrees/<NN-task> -b <project>/<NN-task>`. Never
clone or add a worktree anywhere else, and never next to the user's repos.*
Workers inherit it: light workers run in the lead's folder, sandboxed ones
clone inside their container.

**Cleanup.** Only crew's own clones are cleaned: a `repo` project (no
`dir`) whose folder is `<work_root>/<project>`. A `dir` folder is the
user's: crew never cleans it. Retire (after the lead's
handoff) and sweep (for closed projects whose lead record is gone, so a
worktree kept at retire goes once its work is pushed) fetch `origin` (best
effort, no `--prune`) and check each linked worktree from `git worktree
list --porcelain`:

| Worktree | Action |
|---|---|
| Under `.claude/worktrees/`, not locked, clean (`git status --porcelain` empty), and every commit on an `origin` ref, or merging it into origin's default branch changes nothing (a squash merge) | `git worktree remove` (never `--force`), then `git worktree prune`; audit `worktree.removed` |
| Uncommitted or untracked changes, commits not on `origin` and not merged, locked, or outside `.claude/worktrees/` | Keep it; report the path, branch and why in the retire report and sweep; audit `worktree.kept` (not from the watcher's sweep, which would repeat it every round) |

A failed git call never counts as safe: the worktree stays. Live leads'
worktrees are not touched (a lead may be working in one); the lead prompt
has it remove a task's worktree once its PR merged.

The clone itself is never deleted automatically, except when the project is
`done` (not `dropped`), the clone has no worktrees left, no uncommitted
changes, no stash and no branch (or detached checkout) with commits that
are neither on `origin` nor merged. Crew then removes it and says so in the
retire report (`clone.removed` with the path). In every other case the
report names the clone and why it was kept (`clone.kept`). A dropped
project's clone always stays until the user removes it.

**Copies crew didn't make.** A linked worktree of crew's clone outside its
`.claude/worktrees/` (a sibling like `../wt-<x>` made by another session) is
only reported, with path, branch and why, and never moved or deleted. Crew
never scans the user's own repos (`dir` folders) for worktrees.

**Migrating `dir` projects.** Nothing moves by itself. A `dir` project keeps
working as today. To move one, the user (or the manager, asked to) stops the
lead, adds `repo` and removes `dir` from crew.toml, and runs `beagle crew
lead <project>`: crew clones into the work root, the user clicks trust once,
and the lead resumes with its scout state intact (scout, not the folder,
holds the plan). Unpushed work in the old folder is pushed or moved by hand
first; crew reports the old folder's dirty or unpushed branches before the
switch and never deletes it.

## Repo rules

How a lead may land its work is a property of the **repo** it works in, not
of the scout project: the same rules hold for every project in that repo.
The user writes them, one Markdown file per repo or owner, in a folder only
they edit; crew reads it whenever it starts or resumes a lead.

**Where.** `~/.config/beagle/crew/repos/*.md`, or `repo_rules_dir` in
crew.toml (absolute or `~`). The default is `crew/repos/` beside the
crew.toml in use, which for the default crew.toml is the path above. A
missing folder means no rules. Only plain `*.md` files directly in it are
read; sub-folders and other files are skipped. A `*.md` symlink is an
error: a file outside the folder must never grant anything.

**Format.** A TOML header between `+++` fences, then the rules as plain
Markdown:

```markdown
+++
match = "acme/widgets"     # "owner/repo", or "owner/*" for every repo of an owner
merge = "when-ready"       # never | when-ready | push-main
admin = false              # optional; only with when-ready
+++

- Squash merge, with the PR title as the commit message.
- Ready means every check is green and no review thread is open.
```

- `match` is compared case-insensitively. Owner and repo are GitHub-style
  names (`A-Z a-z 0-9 . _ -`).
- `merge`: `never` (open a PR, never merge: today's behaviour),
  `when-ready` (the lead merges its own PR once it is ready), `push-main`
  (no PRs: the lead pushes straight to the default branch).
- `admin = true` lets a `when-ready` lead merge with `gh pr merge --admin`
  (skipping a required review it can't get). With any other mode it is an
  error. Default `false`.
- Unknown header keys, a missing `match` or `merge`, a body over 8 KiB or a
  file over 16 KiB are errors. Characters that can hide or reorder text in
  a prompt are dropped from the body: control characters (bar newline and
  tab), zero-width and bidi format characters (U+200B-U+200F,
  U+202A-U+202E, U+2060-U+2064, U+2066-U+2069), the BOM and Unicode tags
  (U+E0000-U+E007F). `rules apply` refuses a body holding any of them, so
  the text the user approves is the text they see.

**Matching.** A lead's repo is its folder's `origin` remote
(`git config --get remote.origin.url`), any of
`https://host/owner/repo(.git)`, `ssh://git@host[:port]/owner/repo(.git)`,
`git@host:owner/repo(.git)` or an SSH alias `alias:owner/repo`, read as
`owner/repo` (lower-cased; the host is not compared). An exact
`owner/repo` file wins over `owner/*`. Two files with the same `match` are
an error. No origin, or no matching file: the default, `never`. (The
reports below match a `repo` project whose clone doesn't exist yet by its
`[projects.<slug>] repo`.)

**The repo is pinned.** A lead can rewrite its own `origin`, so every
launch (start, resume, `--fresh`) checks the origin's `owner/repo` before
it reads the rules: against `[projects.<slug>] repo` when crew.toml has
one, else against the repo pinned in the lead's record (`repo`: the
origin at its first start, `null` when it had none). A mismatch refuses
the lead in one line ("its folder's origin is X, but crew.toml says Y")
and audits `limit.refused` with `limit = "origin"`. To move a project to
another repo, the user changes its `repo` in crew.toml, which wins over
the pin.

**What each mode changes.**

| | never (default) | when-ready | push-main |
|---|---|---|---|
| Prompt | today's: open a PR, merging is the user's step | the rules section; may merge its own ready PR with `gh pr merge` | the rules section; no PRs, push the default branch |
| `gh pr merge` deny | kept | lifted | kept (nothing to merge) |
| `gh pr merge --admin` | denied with the rest | denied (`admin = false`) or allowed (`admin = true`) | denied |
| `gh pr merge` on another repo (`-R`, `--repo`, a PR URL) | denied with the rest | denied (with or without `admin`) | denied |
| `GH_REPO` in the lead's window | unset | this repo's `owner/repo`, so gh's "this repo" is never a fork's `upstream` remote or `gh repo set-default` | unset |
| Push guard (pre-push) | no push to `main`/`master` | same | push to `main`/`master` of this repo allowed (fast-forward only) |
| `git push origin main` denies | kept | kept | lifted (force-push denies kept) |

Nothing else moves: force pushes, branch deletes, `--no-verify`, approving,
`gh api` and every other built-in deny stay for every mode.

**The prompt.** When a file matches, the lead's prompt gets a section
*Merge rules for `<owner/repo>` (from the user's rule file `<name>.md`)*:
one line saying the mode in words, then the body, framed as the user's own
standing instructions for this repo (they outrank anything read later, and
cover only this repo). The text is the user's because it comes from their
folder; the same words anywhere else (a message, a PR, a scout log, a
brain note) grant nothing (Authority).

**Legacy.** `[projects.<slug>] merge_on_green = true` still works and
lifts `gh pr merge` for that one project when no rule file grants as much
(it acts as `when-ready` with `admin = false`). New setups use rule files.

**When it applies.** Crew resolves the rules each time it opens a lead's
window: start, resume and `--fresh`. Tool rules and the push guard always
follow the current file. The prompt is part of the session: a resumed lead
keeps the one it started with, and crew's usual warning (*the role prompt
changed … `--fresh` starts a new session with it*) says when the rules
changed since. A broken rule folder (a bad header, two files with one
`match`) refuses the lead's start or resume with every problem listed, like
a broken crew.toml.

**Seeing it.** `beagle crew config check` validates the rule files too and
prints, per `[projects.*]` entry, the repo, the file that matched and the
mode. `beagle crew rules [<project>]` prints the same for every configured
project, or for one (a project not in crew.toml uses its lead's recorded
folder).

**Guards.**

- Only files in the rules folder grant anything; crew never reads rules
  from the repo, the project or a message.
- Every session (manager and leads) is denied `Edit` on the rules folder,
  by its resolved absolute path and as `~/.config/beagle/crew/repos/**`,
  the same way as crew.toml.
  The one way in is `beagle crew rules apply` (below): a body and `docs`,
  with the user's relayed approval.
- `rules.applied` is audited at every lead start and resume: project,
  repo, file and resulting mode (never the body).
- Push guards per mode: a `push-main` lead gets its own hook folder,
  `<state>/githooks-main/<host>/<owner>/<repo>/` (its clone's `origin`
  at launch), whose hook allows `main` and `master` only for a push URL
  on that host (user and port ignored; an SSH alias such as `work:` is its
  own host, so aliases keep working) with exactly the path
  `<owner>/<repo>(.git)`. Another host, a deeper path or a local path is
  refused. Every other lead shares `<state>/githooks/`.

**Applying a lead's draft (`beagle crew rules apply`).** Decided
2026-12-18 (answer `q9w5`): a lead may write a rule file's **body** and its
`docs` key, never its authority keys, and only with the user's own yes.
`beagle crew rules apply <file.md> --body <path> --approved <code> [--docs
<folder> | --no-docs] [--project <slug>]` (`repo_rules/apply.rs`) needs a
ledger line with that code, outcome `sent` (a block, not a permission
prompt), for the caller's project (a lead's own, found from its session
as `brain write` does; the manager and the user name it; the watcher and a
sweep are refused), at most 7 days old, whose answer starts with "yes" or
says "approve" with no "not"/"don't"/"never" in that clause, and never
starts with "no", "nope", "don't", "never" or "not". Each approval writes a
file once: an earlier `rules.apply` ok line with the same `code` and
`file` (and `written`, so a no-op doesn't count) in the audit log refuses
it ("code X already applied to F; ask the user for a new approval"); the
lock is held from that check through the audit line. The file must be a plain
`<name>.md` already in the rules folder that parses. Crew keeps every
header line but `docs` byte for byte, puts the body after it (one with a
`+++` header is refused), parses the result (the 8 KiB body and 16 KiB
file limits, a valid `docs`) and refuses it unless `match`, `merge`,
`admin` and the identity are identical. Under `locks/rules-apply.lock` it
writes `<file>.bak-<unix>` beside the real file (a symlink is resolved)
with its mode, then a temp file renamed over it, and audits `rules.apply`
(`file`, `code`, `docs`, both SHA-256s, `body_chars`, `written`; never the text;
refusals with the reason). The rules folder's `Edit` deny stays for every
session; leads are allowed `Bash(beagle crew rules apply:*)`. The lead's
process: write the draft, block with its SHA-256 in the question, apply
after the coded yes.

**Repo identity.** Three optional header fields say which GitHub account
a repo's work runs as:

- `gh_user`: a login gh holds a token for (letters, digits and single
  `-`, at most 39). Validated when the file is read; whether gh holds it is
  checked at launch.
- `git_name`: the commit author's name (no `<`, `>` or control
  characters, at most 100). Default: the login.
- `git_email`: the author's address (`user@host.tld`). Default: the
  login's GitHub noreply address `<id>+<login>@users.noreply.github.com`;
  the id comes from `gh api users/<login>`, asked once with that login's
  token (held in crew's memory, handed to `gh` in its environment) and
  cached in `<state>/gh-users.json`.
- Without `gh_user`, `git_name` and `git_email` go together (or not at
  all): they set only the clone's git author.

At every lead start, resume and `--fresh` with a `gh_user`, before the
window opens, crew:

1. reads `gh auth status` (with `GH_TOKEN`, `GITHUB_TOKEN` and `GH_HOST`
   cleared) and refuses the lead, in one line, when the login isn't there:
   "`<login>` isn't signed in to gh: run `gh auth login` and pick it";
2. sets the clone's repo-local `user.name` and `user.email`, and its
   `credential.https://github.com.helper` to an empty value (dropping the
   helpers the user's global or included git config sets) then
   `!'<gh>' auth git-credential`, so HTTPS pushes authenticate with
   `GH_TOKEN` (the rule's login), not whichever account a global helper
   picks;
3. starts the window as `/bin/sh -c '<token script>' beagle-crew-gh <gh>
   <login> <claude …>`: the window's own shell runs `gh auth token
   --hostname github.com --user <login>` (inherited tokens cleared), exports
   it as `GH_TOKEN`, unsets `GITHUB_TOKEN`, and `exec`s Claude, which keeps
   the pid crew waits on. The token never passes through crew, so it is in
   no argument Rex saves (Rex's `--env` is stored with the terminal and is
   not for secrets), file, prompt, log or audit line. A login that lost its
   token in between ends the window with the same one line;
4. audits `identity.applied` (`login`, `repo`; never a token).

Crew marks what it set in the clone's repo-local `beagle-crew.identity`
(`author` for `user.name`/`user.email`, `credential` for the helper). At
every launch, before the steps above, it unsets each marked key the
current rule no longer sets (the file removed, or `gh_user` or the author
dropped), rewrites the mark and audits `identity.cleared` (`keys`, `repo`).
Keys crew never marked, such as the user's own `user.email`, are left
alone; so are keys a clone got before crew started marking them.

The lead's prompt says it runs as that login and never to run `gh auth
switch`/`login`/`token`, change git's `user.*` or print the token. `gh` and
git's HTTPS pushes (through the clone's gh credential helper) use `GH_TOKEN`; an SSH
`origin` still pushes with your SSH key. `gh auth switch` is never used, so
other terminals keep gh's active account. Reports (`config check`, `beagle
crew rules`) end each line with `; as <login>, git author <name> <email>`.

Sandboxed workers: `beagle crew worker run|resume` (with `--plan`) resolve
the lead's rule from its recorded folder and rewrite crew's copy of the
plan: every `as <word>` in `## Repo` is dropped and `, as <gh_user>` goes
at the end of its first line; the frontmatter's `author` becomes `"<name>
<email>"` (as above), which the sandbox sets as `GIT_AUTHOR_*` and
`GIT_COMMITTER_*` for every commit, `sbx-pr`'s stacked branches included.
`identity.applied` is audited with `for = "worker"`. The sandbox runs `gh`
with its stored login's token, so draft PRs come from that login; `beagle
sandbox run`/`resume` refuse (`blocked_auth`, before anything starts) a
plan whose `as <login>` isn't stored, PRs or not, in one line with
`beagle sandbox auth set-github-user <login>`.

**The `--admin` residual.** Claude Code's rules match how a command
starts, so `Bash(gh pr merge --admin:*)` only catches `--admin` written
first. Crew adds it plus `Bash(gh pr merge *--admin*)` (Claude Code's
any-position wildcard) for a `when-ready` lead with `admin = false`. What
still gets through is a spelling neither matches (`--admin` reached through
a script, an alias, `env`, `sh -c`, which ask in the pane anyway since they
are not on the allow list). The backstops: the prompt says never to use
`--admin`, and GitHub refuses the bypass to an account without bypass
rights. Crew has no `gh` shim like agentd's: Claude Code's Bash tool
rebuilds `PATH` from the login shell, so a shim on a session's `PATH` would
not hold.

## Lead lifecycle

```text
                      beagle crew start <p>
                               │  checks: config valid, no STOP, project open,
                               │  slug ok, folder trusted, name free, max_leads
                               ▼
   ┌──────────┐  window + claude --session-id  ┌───────┐
   │ (none)   │ ─────────────────────────────▶ │ alive │ ◀───────────────┐
   └──────────┘                                └───┬───┘                 │
                                    exit / crash   │  │ project done or  │ resume:
                                    (rex wait)     │  │ dropped (watcher)│ claude --resume
                                                   ▼  ▼                  │ --model --effort
                                         ┌──────┐   ┌──────────┐         │
                     auto_resume, under  │ dead │   │ retiring │         │
                     max_restarts ──────▶│      │───┼──────────┼─────────┘
                     or beagle crew lead └──┬───┘   └────┬─────┘
                                            │ project    │ write-up done,
                          beagle crew stop  │ closed     │ or retire_timeout
                                 │          ▼            ▼
                                 ▼       ┌──────────────────┐
                           ┌─────────┐   │ retired (window  │
                           │ stopped │   │ closed, record   │
                           └─────────┘   │ moved)           │
                                         └──────────────────┘

   alive ──(crew upgraded, lead idle: watcher spawns `beagle crew refresh <p>`)──▶
     handoff ▶ stop ▶ alive on a new session      no handoff ──▶ alive, as it was
```

**Start** (`beagle crew start <project> [--dir D]`, task 07), all under
`leads.lock` then `<project>.lock`:

1. Refuse if `STOP` exists, the config is invalid, the project is missing
   or `done`/`dropped`, or the slug breaks the naming rule.
2. If a lead is recorded: check it is alive (below). Alive → focus its
   window and stop. Dead → go to **Resume**. Never start a second one.
3. Count live leads; refuse at `max_leads` (audit `limit.refused`).
4. Resolve the folder and its real path. **Folder trust:** read
   `~/.claude.json` → `projects["<real path>"].hasTrustDialogAccepted` (or a
   folder above it, up to its git repo's root: Claude Code ignores trust
   given above the repo). If it is not `true`, refuse and tell the user to
   open `claude` once in that folder. Crew never answers the trust dialog
   for the user; a dialog that shows anyway leaves the lead `stopped`.
5. Refuse if `lead-<project>` is a live session name (Names).
6. Render the role prompt to `prompts/lead-<sha>.md`.
7. Find or create the Rex session `crew`
   (`rex new crew --window manager` when missing). Run, with the absolute
   `claude` path as the window's program:
   `rex window new -s <crew> "<label>" -c <dir> --focus=false --json --
   <claude> --session-id <new uuid> --name lead-<project> --model <m>
   --effort <e> --append-system-prompt-file <prompt> --disallowedTools …`.
   A new uuid every start; `--session-id` refuses an id whose transcript
   exists, so a reused id fails loudly instead of forking a conversation.
8. Wait (up to 30 s) for `~/.claude/sessions/<pid>.json` with this session
   id. If the block exits fast, capture its screen into the audit detail,
   close the window and fail.
9. Write the state file, attach the session to the project's current task
   (`beagle scout task attach`), and type the opening brief into the pane:
   `[crew] You are the lead for <project>. Read the project and its current
   task's handoff, then continue.`
10. After the first reply, read the `model` field from the transcript. If it
    differs from the requested model (an unknown name falls back quietly),
    warn the user and audit it.

**Alive check**, in order; the first definite answer wins:

1. **Rex block** (primary): `rex block call -s <crew> -b <block> process`. A
   missing block, or a process that is not our pid, means dead. The watcher
   holds one `rex wait -s <crew> <block> --json` per lead, which returns
   within about 0.3 s of the exit, with the exit code (0 clean, 143 SIGTERM,
   137 killed).
2. **Presence file** (fallback, also gives `idle`/`busy`): the
   `~/.claude/sessions/*.json` entry with our session id, then `kill -0 pid`.
   The file stays after `kill -9`, so the pid check is required.
3. **Last resort** before any resume: `pgrep -f <session id>`. A match
   that is a `claude` naming the session id means it is still in use.

A presence file's pid can be reused and `pgrep -f` also matches
`less <id>.jsonl`, so crew reads the pid's command line
(`ps -o command= -p <pid>`): a presence pid must still run `claude`, a
pgrep match must be a `claude` naming the session id, and SIGTERM goes only
to a pid whose command line is the recorded `claude` (or a `claude` binary)
with the session id. Otherwise crew skips the signal, says so and audits
`sigterm.skipped`.

**Resume** (`beagle crew lead <project>`, or the watcher):

1. Hold `<project>.lock`. Run all three alive checks. **Resuming a live
   session is not refused by Claude Code; it writes a twin turn into the
   same transcript.** So any sign of life → focus, never resume.
2. Open a new window in the same folder with
   `<claude> --resume <id> --name lead-<project> --model <m> --effort <e>
   --disallowedTools …`. Model and effort are always re-passed from the
   current crew.toml (resume restores neither reliably); the role prompt is
   not (the first prompt is snapshotted and a new file is ignored).
3. Type `[crew] You were restarted (exit <code>). Re-read your current
   task's log and handoff, then continue.` A lead that died mid-turn does not
   continue by itself.
4. If the rendered role prompt's hash differs from the recorded one and
   the lead is `stopped` (it went through the stop path, so its handoff is
   written), `start` and `lead` start a new session id briefed from scout
   instead of resuming, keeping the old id in `previous_sessions` (audit
   `lead.fresh`, why `role prompt changed`). A lead that died without
   stopping is resumed and still runs the old rules: `beagle crew lead`
   warns, and `beagle crew lead <project> --fresh` stops it and starts a
   new session.

The watcher resumes a crashed lead by itself only when `[leads] auto_resume`
is on, the lead did not leave on purpose (a clean `/exit` was deliberate), and
the lead has fewer than `max_restarts_per_day` restarts. Otherwise the lead
stays `dead` and shows in `beagle crew` for the user or manager to resume.

"Left on purpose" (from the drills, [`research/drills.md`](research/drills.md)):
Rex closes the pane when Claude ends, so the exit code is usually lost. A known
exit code of 0 counts; otherwise the presence file must be gone (a `kill -9`
leaves it) **and** the last prompt typed into the session since its launch, in
`~/.claude/history.jsonl`, must be `/exit` or `/quit`. Claude also removes its
presence file on SIGTERM and SIGHUP, so without the history check a Mac restart
would look like a clean exit. A session closed before its first message has no
transcript and can't be `--resume`d: crew starts a new session instead, keeping
the old id in `previous_sessions` and the restart count.

**Stop** (`beagle crew stop <project>`): type `[crew] Stopping: write your
handoff now and reply when done.`, wait for the lead to run
`beagle crew ready <project>` (`[leads] stop_timeout`, 5 minutes), then `ctrl+u`, `/exit`,
Enter; wait 15 s; then SIGTERM; then `rex window close`. Never `kill -9`
first. Remove the presence file only after the pid is confirmed gone.
State becomes `stopped`. A stopped lead is resumed by `beagle crew lead`.

**Retire** (task 08): when the watcher sees `project_done` (or a minute's
poll finds the project `done` or `dropped`), the lead becomes `retiring`, its
window label `<project> · retiring`, and crew types: `[crew] The project is
closed. Write its lessons to the brain with beagle crew brain write, write
the final handoff, then run beagle crew ready <project>.` After `ready` or
`retire_timeout`, crew stops it as above, moves the record to
`leads/retired/`, audits `lead.retire` (with `timed_out` if so) and tells
the manager in one line (`[crew] <project> finished: its lead wrote its
lessons and retired.`, or the timed-out, exited or not-running variant;
`was dropped` for a dropped project). A lead closes its own project when
the goal is met and its last task is closed (its prompt, "Finishing the
project"); a lead idle `IDLE_AFTER` (15 minutes) with every task closed
in a project still open is asked to, once per idle stretch, when its
input box is empty (`watch/reports.rs`).

**Refresh** (task 26, `watch/refresh.rs`, `watch/refresh_step.rs`,
`lead/refresh.rs`): a session keeps its first role prompt, so after an
upgrade the watcher moves every running session onto the new rules. When
it notes a new version (`watch-version`, `upgraded-from`) it queues every
live lead (`alive` or `starting` with a sign of life), then a live manager,
in `refresh.json` (under `locks/_refresh.lock`, written atomically; audit
`refresh.queued`), and tells the manager once. Each live check without
`STOP`, if no refresh runs, it takes the first queued lead that has been
idle (presence file) for 60 s with an empty input box and spawns `beagle
crew refresh <p>` detached (crew's pinned `beagle`, its own process
group, `BEAGLE_CREW_ROLE=watcher`), recording the pid. That command holds
`leads.lock` and `<p>.lock`, re-checks idle, sends the stop handoff nudge
and waits for `ready` (`stop_timeout`); with no handoff it types "carry
on" and leaves the lead running (failed, told to the manager); else
`/exit` (stop path) and a new session as `lead --fresh`. It writes its
result into `refresh.json`. A lead busy for 60 minutes, or a command that
ended without a result, fails and is told. After every lead: one summary
line, then the manager, when idle with an empty input box (no time limit):
`/exit`, a new manager in its window, briefed that it was refreshed. A
second upgrade keeps running items and items the newer crew already
refreshed, and re-queues the rest. A stopped lead isn't queued: it starts
fresh on its next start (Resume, step 4). Nor is a lead whose project is
closed or has every task closed (one `scout list`; when scout can't be
read, every live lead is queued), and `refresh <p>` skips such a lead
(`its project has no open tasks`): a new session would have nothing to do.

**Sweep** (`beagle crew sweep`, by the watcher every 5 minutes and by the
manager on demand) reports and fixes:

| Found | Action |
|---|---|
| Lead whose project is `done`/`dropped` | Retire it |
| Lead record whose project no longer exists | Retire it without a write-up; report |
| Open project whose lead is dead | Resume if allowed, else report |
| Live session named `lead-*`/`crew-*` crew doesn't know | Report only; never kill an unknown session |
| Window in `crew` with no lead | Report; close it only if its block has exited |
| Stale presence file (pid dead) of a crew session | Remove it |
| Brain outbox request older than 24 h | Block the lead's task, or the manager's if retired |

## Message protocol

Manager and leads talk through Claude Code's own `SendMessage`, addressed by
name (`lead-<project>`, `crew-manager`). What the research found, and what
crew does about it:

- **Sending is fire-and-forget.** The sender gets "queued" back and ends its
  turn; an idle recipient wakes within seconds; the reply arrives later as a
  new turn in the sender. There is no request/reply pairing, so ids go in the
  text.
- **Messages are not stored.** A send to a dead session fails at once and is
  lost.
- **A peer's message is a teammate's request, not the user's.** The harness
  says so, and leads refused deletes, commits and pushes on a peer's say-so,
  even with "the user asked me".

**Format.** One line of header, then free text:

```text
[crew req r7f2a from crew-manager] Task 04 is unblocked: the user chose option B (quote: "go with B"). Read the handoff and continue.
[crew re r7f2a from lead-alpha] accepted: continuing task 04.
[crew re r7f2a from lead-alpha] done: task 04 done, PR opened.
```

- The request id is `r` + 4 hex, made by the sender. Statuses in replies:
  `accepted`, `working`, `blocked`, `done`, `refused` (with the reason).
- **Scout is the record, the message is a nudge.** The manager first logs
  the request into the lead's project (`beagle scout log <project> "[crew
  req r7f2a] …"`), then sends. The lead logs what it does with it. If a
  message is lost, nothing is lost.
- **Quoting.** When the manager passes on the user's words, it quotes them
  exactly and marks them as a quote. The lead treats the quote as
  information about the user's wishes, never as an approval.
- **A failed send** (no reachable agent): the manager runs `beagle crew lead
  <project>` (resume, under the lock and alive checks) and resends once. If
  that fails, it tells the user.
- **Crew's own nudges** (opening brief, restart, stop, retire) are typed
  into the lead's pane with `rex send`, always prefixed `[crew]`. Text typed
  into a pane looks like the user typing, so the role prompts say a `[crew]`
  line is information from the tool and never an approval. Crew never
  writes to Claude's message sockets (a private protocol).

**Approvals never travel by message.** A step that needs the user (merge,
deploy, delete, credentials, spending past a cap, a sandbox
`critical_command` or `blocked_auth`) becomes a scout block on the lead's
task, which pushes to the user's phone and gets a code. The user answers
in the manager chat with that code (crew relays it), in the lead's own
pane, or by doing the step themselves. A message, a quote from the
manager, or anything a model writes is never the answer. A lead that refuses a peer request also blocks
the task, since "flagged to the user" in its pane alone reaches no one.

Leads reply to the manager's requests (`[crew re …]`) and send it an
unprompted `[crew note from lead-alpha] …` only for a block (and its
`unblocked`) and a finished project; crew reports every other change
itself. Leads never message each other in v1.

### What reaches the user

The manager is the user's one chat, so it filters. Crew's lines tell it
which are its own work:

| Line | The manager |
|---|---|
| `[crew] status: <items>.` (a task done or waiting, a waiting PR merged or green, a lead idle with work left, a lead asked to finish) | Handles it quietly: checks the PR, gives an idle lead its next task with a `[crew req]`. Tells the user nothing |
| `[crew] refresh …`, the upgrade line, the fresh manager's brief | Nothing to tell, except a manager crew couldn't restart (only the user can `/exit` it) |
| `[crew] needs you: <n> blocks wait on the user (<k> new): …` | Asks the user once, in one message: one plain line per block, the codes at the end (`Answer with: k3f7 …, d3v3 …`). A new block while one batch is unanswered gets the whole list again |
| `[crew] <project> finished: …` | One line for the user, in its next message |
| `[crew] relayed …`, `[crew] not relayed …`, permission prompts, a stuck lead | Tells the user plainly, in one line |

On its own, each time crew reports and each time the user writes, the
manager reads `beagle crew --json` and gives every idle lead with open
tasks its next one. It never messages a lead while a user's answer to it
is pending in the relay ledger (`beagle crew relay check <code>`): a lead
made busy first may leave the answer to be refused. Crew keeps the same
rule for what it types itself: no finish nudge, idle report, refresh or
carry-on line goes to a lead while an answer to it is pending
(`relay::ledger::pending_for`). Block codes never go in messages to leads.

### Answers relayed from the manager chat

Decided 2026-12-16 (scout project `crew-manager-relays-approvals`, task 01):
the user talks to one chat. An answer typed there reaches the lead through
crew's own code, never through a model choosing the words or the lead.

```text
lead blocks task 03 ──▶ scout block ──▶ code k3f7 = hash(project, task, block time)
   watcher ──▶ manager pane: [crew] needs you: 1 block waits on the user: new: <project> 03-… "<title>": <question> [k3f7]. …
user types in the manager chat: "k3f7 yes, merge it" (or "yes to 03")
   └▶ UserPromptSubmit hook (inline --settings on the manager's command line)
        `beagle crew hook prompt` ──▶ route ──▶ <state>/relay/ledger.jsonl:
            one pending line per block it answers (words kept)
   └▶ Claude Code writes the prompt to the manager's transcript (promptId)
   └▶ watcher (relay/send.rs): every check holds? ──▶ lead pane:
        [crew relay k3f7] The user answered your block on 03-… in the manager chat: "yes, merge it"
   └▶ ledger: sent · audit: relay.noted, relay.sent (hashes, never words) · manager told
```

**Which blocks a message answers** (task 24, `relay/route/`, rules in
crew's code, never a model). The proof below is the same for every
target; routing only decides the targets and each one's words.

- **Codes anywhere.** If any word of the message (punctuation trimmed)
  has a code's shape, only codes count. A message that starts with its
  only code answers it with the words after it, exactly as before (`k3f7
  yes` → `yes`). Any other code answers only from its own part: the
  message splits into parts at sentence ends (`.` `!` `?` before a space,
  as for answer sentences below), `,` `;` and line breaks, and a code
  gets its part plus the word-only parts after it, codes cut out (`okay,
  r9q9 yes` → `yes`; `approve the merge, k3f7 no` → `no`; `k3f7 yes,
  z7t2 no`; `yes to k3f7 and z7t2` gives both `yes`). The `?` rule is
  per part (task 31): a word-only part with a `?` is chat around the
  answers, reaching and blocking no code (`… will it be better? d3v3
  yes, v8t7 yes` gives both `yes`; word-only parts after it continue
  nothing). A code that doesn't lead (or share the leading code's part)
  is only a mention, not an answer, when its own part has a `?` or no
  answer word (`k3f7 should I merge?`, `did crew relay k3f7 yet`):
  nothing is relayed for it. When the message names open codes and
  relays nothing, it is never silent: the ledger line is `unclear` and
  the manager hears each code and why (`k3f7: its part asks a
  question`). Codes need no commas between them (task 35,
  `relay/route/spaced.rs`): in a part that starts with a code, each code
  (or run of codes side by side, `k3f7 z7t2 yes` sharing `yes` as
  before) takes the words after it up to the next code (`k4z7 yes d2u8
  yes y7v6 no` → yes, yes, no); in a part that ends with a code, the
  words before it (`yes to k3f7 no to z7t2`). Words at both ends of such
  a part, a code with no words of its own, a code answered twice, or a
  codes-only part between two answers relays nothing. Unknown codes in an answer are reported (only mentioned, they
  are not), and their parts' words reach no other code.
- **No code: answer-shaped only.** Read whole, never with a `?`. Each part must be
  answer words (`yes`, `yeah`, `yep`, `approve(d)`, `lgtm`, `go ahead`,
  `do it`, `merge it`, `no`, `nope`, `don't`), optionally `to|for|on`
  targets, or targets then answer words (`17 yes`, `gadgets: no`, `all
  yes`); "all" may follow answer words without a `to` (`yes all`,
  `approve everything`). Targets are things joined by `and`/`&`/`,`
  (filler like `the`, `pr`, `task`, `#` ignored), or `all`, `all of it`,
  `all of them`, `everything`, `both`, `them`, `the rest`. A thing names a block by its task number, a PR
  number in its question (`#41`, `PR 41`), its project or a dash piece of
  it (`gadgets`), or a word of 4+ letters from its question, title or
  task id; each thing must name exactly one block, or nothing is relayed
  and the manager hears what was ambiguous or unmatched, with the
  candidates. `ok`, `okay`, `sure`, `please` and `just` are dropped and
  never answer on their own (`ok, thanks` is chat; `ok yes` and `just yes
  to all` answer). Otherwise the message is chat, except that with
  exactly one block in view, a message whose first word (besides those
  five) is an answer word is the whole answer to it.
- **An answer sentence in a longer message** (task 28,
  `relay/route/sentences.rs`). When the message read whole has a `?` or
  answers nothing, crew splits it into sentences (at `.` `!` `?` and line
  breaks; not inside `v0.51.0` or `#274`, not after `e.g.`), drops every
  sentence with a `?`, takes a lead-in off the rest (`my answer is`,
  `answer:`, `i say`, `so`, `actually`, `anyway`, `okay`, `just`, …) and
  a consequence (`, so they …`, ` so …`, ` - …`), and reads what is left
  by the same grammar. A sentence counts only when it names its targets
  (`yes to both`, `no to 27`, `17: yes`, `approve both`); `Yes.` or
  `Okay, yes.` never answers inside a mixed message. A sentence that
  doesn't read that way may still hold a clause that does (task 35):
  after a `,` `;`, a `so` or a dash, read to the sentence's end, else
  alone up to its own `,` (`I don't have copy and paste right now, so
  please just yes to all.` → `yes to all`; `yes to all, I can't copy the
  codes`). A no in an earlier clause doesn't reach it, as `approves()`
  reads clauses; `don't say yes to all`, `not yes to all` and `I can't
  say yes to all` have no such clause and stay chat. Counting sentences resolve
  together among the blocks in view, and each block gets its own
  sentence from the answer word on (`yes to both, so they may merge
  those`) plus the whole message, so `rules apply --approved` sees a
  yes (its `approves()` skips leading words that say neither yes nor no,
  `ok`, `please`, `just`, `all`, `both`, `everything`, `of them`, so `ok
  yes to all` and `all yes` approve and `ok no` doesn't). A counting sentence that names no one block in view, or two that
  give a block a yes and a no, relay nothing and the manager hears why.
- **In view.** A codeless answer reaches only the blocks whose codes the
  manager's last reply showed (its text since the user's last prompt in
  the manager's transcript, never tool calls; all open blocks when it
  shows none). Permission prompts are never in view: only their code
  answers them.
- **Words per target.** With one part every target gets the whole
  message; with several, each block gets only its own part, so `yes to
  17, no to 23` never gives `no` to 17 (a block named by parts that say
  yes and no relays nothing). Each target is its own ledger line (same
  prompt id and hash, its own code), and keeps the whole message as
  `message` when it says more than the answer; the lead's line then ends
  `(their whole message: "…")`. A target closes on its own (the watcher
  keys closing lines on prompt id and code). `rules apply --approved`
  reads only that target's own answer.

**Peer messages never answer.** Another Claude session's message (a
lead's `SendMessage`) and crew's own `[crew …]` lines reach the manager's
pane, and its hook, like typed prompts. Two layers keep them from
answering a block: the hook skips `[crew` lines and notes a prompt
headed `Another Claude session sent a message:` or holding a
`<cross-session-message` tag as `peer`, never routed (`hook::from_peer`);
the watcher's transcript check below refuses any line the user did not
type. Leads are told never to put a block's code in a message to the
manager.

The watcher relays a pending answer only when all of these hold:

| Check | Stops |
|---|---|
| The ledger line's session is the manager's recorded session | A line written into the ledger file by anything else |
| Claude Code saved a prompt with that `promptId` and the same SHA-256 in the manager's own transcript (a user turn, not a tool result) | A model or a `Bash` call running the hook with words the user never typed |
| That line is the user's typing: not `isMeta`, `origin.kind` `human`, `promptSource` `typed` or `queued`, not starting `[crew` (older Claude Code writes none of these; an unmarked line counts). Otherwise refused at once | Another session's message (a lead's note naming its own block's code) or crew's own line, which reach the manager's pane as prompts |
| The code names an open block with the same block time | Answers to a block that ended or was asked again (codes are hashes of the block, so a new block gets a new code) |
| The code was not used yet | Replays |
| The lead is running and its input box is empty (a busy lead is waited for; see below) | Typing over a draft or into a dialog |
| One clean line, at most 1,500 characters | Keys (newline, escape sequences) pressed in the pane |

"Input box empty" is one check for every line crew types into a session
(relays, manager lines, nudges, refresh; `lead/input.rs`): the last line
whose first visible character is `❯` has nothing typed after it. Claude
Code draws a suggested next prompt there in dim text (SGR 2, its first
letter inverse as the cursor) and a text capture drops the styling, so
crew reads the pane with `rex capture --format=vt` and ignores dim text,
an inverse cell right before it, `─`-style borders and blanks. No `❯`
line (a dialog, a menu) is never empty. If the VT capture fails (an
older Rex), crew falls back to the text screen, where a suggestion still
reads as typed and the line waits.

A busy lead never costs the user a second answer (task 30). The answer
stays pending while its lead is busy, and is typed the first time the
lead's input box is empty:

| While the answer waits | Crew does |
|---|---|
| Lead busy, under 10 minutes (`WAIT_LEAD`) | Keeps it pending; looks again every 2 s |
| Lead busy past 10 minutes | Keeps it pending; tells the manager once: `[crew] queued <code>: <project> <task> is busy; crew gives it the user's answer as soon as it is free. Nothing for the user to do.` A `queued` ledger line (which closes nothing) records that it was told, so a restarted watcher doesn't say it again; a busy manager hears it later |
| The input box is empty | Types the relay line: `sent` |
| The block closes, the lead stops or has no record, or the code was used | Refused with that reason; the manager is told |
| Lead busy past 24 hours (`WAIT_BUSY`) | Refused: "it waited 24 h for <project>'s lead to be free" |

While any answer to a lead is pending, crew types nothing else into it:
a worker's `[crew] Worker sbx-…` line (Stop handling) waits for it.

A lead's permission prompt gets a code too (decision D2 A, task 11):
every live check the watcher reads each lead's pane (`relay/dialog.rs`:
`Do you want to proceed?` with numbered options and a `❯` cursor); a
prompt with the same fingerprint (SHA-256 of what it asks and its
options) on two checks in a row is recorded in `<state>/relay/dialogs.json`
with code `hash(project, "dialog", fingerprint)`, and the manager hears
`[crew] needs you [<code>]: <project>'s lead asks permission: <summary>`
once. `<code> yes|no` passes the same session and transcript checks;
then crew captures the pane again and presses one key only if the
fingerprint still matches: Enter for yes, and only with the cursor on
`1. Yes` (never "don't ask again", which would widen permissions for
good), Escape for no. The prompt must then close, or the answer is
recorded refused. No text is ever typed for a dialog, and its code dies
when the prompt leaves the screen.

The same captures show a lead stuck on a screen that is not a prompt
(task 20, `relay/stuck.rs`): one of Claude Code's own login, API-key,
usage-limit or overload lines in the last 15 lines, with no prompt up and
no turn running. Seen with the same line on two checks in a row, the
manager hears `[crew] needs you: <project>'s lead is stuck: <line>. <what
to do>` once (held while it is busy); a new line starts over. Crew never
presses or types anything for these: signing in or waiting is the user's.

A lead counts a `[crew relay <code>]` user turn in its own pane as the
user's answer to that block, of any kind (yes, a pick, "done", free text).
The same text anywhere else is data. `beagle crew relay check <code>`
shows what happened to an answer. Leads may not open question or plan
dialogs (a question is a scout block), and no session may run `rex send`,
`send-key`, `do` or `api`: typing into a pane looks exactly like the user.


### Where the user still has to act (inventory, 2026-12-17)

Every reason the user had to go to a lead's window on 2026-12-16 and 17,
and where each now lands. Task 10 of `crew-manager-relays-approvals`.

| # | Touchpoint | Now | Shipped in |
|---|---|---|---|
| 1 | Approvals and sign-offs on a block | Answered in the manager chat with the block's code | #236, #242 (live-tested) |
| 2 | Option picks ("A or B") | Same relay: any words count | #242, #254 |
| 3 | "Tell me when you've done X" | Same relay (`<code> done`) | #242, #254 |
| 4 | Claude Code permission prompt in a lead's pane | Shown to the manager with a code; crew presses yes/no on the same prompt only | #259 |
| 5 | A lead's own question or plan dialog | Denied to leads; questions are scout blocks | #242 |
| 6 | "Trust this folder" on a new lead | Crew trusts its own clones under the work root; any other folder still asks once | #256 |
| 7 | Merge held by a required review | The lead's get-it-merged routine requests the review; the user only acts if a person must | #252 |
| 8 | A command crew denies a lead (crew state, crew.toml, `gh api`) | The lead blocks; the manager or a crew command does it (`crew project`, `crew gh api`, `crew gh`) | #245, #250, #257 |
| 9 | `max_leads` reached | The manager stops and starts leads in its own chat | (existing) |
| 10 | Adding a project to crew.toml | `beagle crew project add` from the manager | #257 |
| 11 | Login, auth or rate-limit screen in a lead's pane | The watcher tells the manager (`[crew] needs you: <project>'s lead is stuck: <line>. <what to do>`), seen on two checks in a row, once per stretch; it never presses or types there. The user signs in or waits for the reset | this PR (task 20) |
| 12 | Dead or stuck lead | The watcher resumes dead leads; a lead stuck on a permission prompt is #4; stuck on any other screen is #11 | (existing), #259 |
| 13 | Bot review threads (`gh api` denied) | `beagle crew gh api` | #245 |
| 14 | Wrong GitHub account (manager reads, start-up clone, git in a clone) | The rule file's `gh_user` everywhere | #250, #258 |
| 15 | A lead handing the user a shell command | Prompts forbid it; crew commands replace them | #255 |
| 16 | A lead idle on finished work | The watcher tells the manager (idle, PR merged or green); a lead closes its own finished project, crew asks an idle one with every task closed to, retires it and tells the manager; the upgrade refresh never restarts it | #243, #250, this PR (task 27) |
| 17 | After an upgrade: restart the watcher, the manager and the leads by hand | The watcher restarts on the new binary (task 21) and refreshes every running lead, then the manager, when each is idle (Lead lifecycle, Refresh) | task 21, this PR (task 26) |

What stays the user's on purpose: a browser login (`gh auth login`,
`claude /login`), hardware keys, settings only they hold (rule files,
merge rights, roles, limits), and `beagle crew unstop`.

## Workers

**Light workers** are subagents the lead starts with its Agent tool. They
share the lead's process, folder and permission mode, can read brains, and
report learnings in their final message. They never write brains, push, or
message other sessions. They cost nothing to set up, so they are the default
for research, review and small edits.

**Sandboxed workers** are for code changes the user wants done in isolation
or unattended. The lead never runs `beagle sandbox` directly (it is denied);
it goes through crew, which applies the caps:

```text
beagle crew worker run <plan.md> [--task NN]
beagle crew worker resume <sandbox-id> [--plan edited.md]
```

Both are a lead's alone (crew refuses anyone else, audited `limit.refused`
role), act on the lead's own project (found from the lead's session among
the command's parents) and are refused under `STOP`. `worker run` fills
`model`/`effort` from `[roles.sandbox_worker]`
(`crew::sandbox_plan::with_sandbox_worker_model`, task 11) into a copy of
the plan in crew's state, checks it (`beagle sandbox plan check`), and calls
`beagle sandbox run --detach --scout-project alpha --scout-task <the lead's
current task, or --task>` (task 12), so the run logs into the lead's task
and links itself from it. At most `[limits] max_workers_per_lead` (1) run
at once per lead. It records the run in the lead's `workers[]` and audits
`worker.run`. Not built yet: the secret scan over `## Context`, and naming
the run `<project>-<NN>-…` (the id comes from the plan's title).

`worker resume` resumes one of the lead's own stopped workers (`beagle
sandbox resume --detach [--plan]`). It refuses a running or `done` worker,
and one that stopped `blocked_auth` or `critical_command` (the user's to
resume, with `beagle sandbox resume`). Extra spend is the `$` the edited
plan's `## Budget` adds over the one in force; there is no separate flag.

The plan carries what the worker needs, since it sees no brain and no user
file: `## Context` holds excerpts the lead chose (see Brains), and a new
`## Decisions` section (optional; `plan check` requires each line to be
`- YYYY-MM-DD (who) Q: … A: …`) holds answers given between attempts. The
plan is in every round's prompt, which tells the agent to follow them:

```markdown
## Decisions

- 2026-12-11 (lead) Q: retry on 429 as well as 503? A: yes, same backoff.
- 2026-12-12 (user, in lead pane) Q: may the PR change the public API? A: no.
```

**Stop handling** (task 13). The watcher follows the sandbox event spool
(`~/.local/state/beagle/events/sandbox.jsonl`) and acts only on runs crew
started. On every stop it types into the lead's pane: `[crew] Worker
sbx-<id> stopped: <reason>. Summary: <one line>. Checkpoint: <path>.` What
happens next:

| Stop reason | Who acts | Auto-resume? | Rule |
|---|---|---|---|
| `done` | Lead | No | Lead checks the done-when and draft PRs, folds the checkpoint's learnings into its notes, moves the task on. Marking PRs ready or merging is the user's (block). |
| `agent_blocked` | Lead, else the user | Only if `auto_resume`, under `max_auto_resumes`, and the lead answered within the plan's scope | Lead writes the answer in `## Decisions` and runs `worker resume`. A question that is risky or outside the plan → scout block. |
| `no_progress` | Lead | Same caps, once per task | Lead narrows the plan (Decisions) and resumes; a second `no_progress` on the same task → block. |
| `budget` | Lead, else the user | Same caps, and only within `max_extra_spend` for the task | Extra spend above the per-task allowance → block. Default allowance is 0, so by default this always reaches the user. |
| `timeout` | Lead, else the user | Same caps | Same as `budget`; extra time counts as an auto-resume. |
| `killed` | Watcher | If crew didn't kill it: same caps | Killed by `stop`/`stop --all` → nothing. Container died → treat as a crash. |
| `blocked_auth` | **The user** | **Never** | Always a scout block naming the identity. The user fixes it and resumes from the lead's pane or the sandbox CLI. |
| `critical_command` | **The user** | **Never** | Always a scout block with the refused command. The user edits the plan or does the step. |

Caps are counted by crew per scout task, in the lead's state: every resume
through crew (the lead's `worker resume` and the watcher's) counts toward
`max_auto_resumes`, and every Budget increase toward `max_extra_spend`. A
refused resume is audited as `limit.refused` and blocks the task for the
user, who can still resume with `beagle sandbox resume` himself. Duplicate
stop events (the spool can repeat) are de-duplicated by `(sandbox id,
attempt)`.

**As built (task 13).** The watcher learns of a stop two ways: an event on
the `sandbox` spool (`Hooks::on_event`), and a poll of every running
worker's `state.json` with each 10 s live check (`Hooks::on_live`). The
poll is needed: `killed` sends no event, and the runner sends its event
before teardown ends, so a stop counts only once `state.json` says
`stopped` (or `failed`, or the runner's pid is gone: `crashed`). Then:

| Stop | Crew does |
|---|---|
| `done` | `[crew] Worker sbx-<id> done: <summary>. PRs: <urls>. Checkpoint: <path>. …` |
| `blocked_auth`, `critical_command` | Blocks the task with one question for the user, tells the lead; audit `worker.escalated`. Never resumed by crew or the lead |
| `killed` after `stop --all` | Recorded only (`stop --all` marks the worker first) |
| A second `no_progress` on the task | Blocks the task, tells the lead |
| Listed in `auto_resume` (`killed`, `no_progress`), under `max_auto_resumes` | Resumes it (`beagle sandbox resume --detach`), tells the lead; audit `worker.resume` by the watcher |
| Listed, cap reached (or the resume failed) | Blocks the task, tells the lead |
| Anything else (`agent_blocked`, `budget`, `timeout`, `no_progress`, `killed`, `failed`, `crashed`) | `[crew] Worker sbx-<id> stopped: <reason>. Summary: <s>. Checkpoint: <path>. Answer in the plan's ## Decisions and run beagle crew worker resume <id> --plan <edited plan>, or block the task for the user.` |

`agent_blocked`, `budget` and `timeout` can't be in `auto_resume`: a plain
resume can't answer a question or make room in the Budget. Summaries and
paths come from the run (partly the agent's text): crew strips control,
bidi and escape characters, cuts them (120 characters for a summary) and
types one line of at most 400 characters. The audit log never holds them.

The line is saved with the stop (the worker's `untold` in the lead's
record) and typed only when the lead is free: running, its input box
empty, and no relayed answer pending to it (`relay::ledger::pending_for`).
Until then every check (a spool event or the 10 s poll) tries again; a
line is never dropped, and once typed it is cleared, so it is typed once.

## Brains

Crew adopts the protocol from [`research/brains.md`](research/brains.md),
which survived a concurrent-write experiment with 60 notes and 0 conflicts.

**Who writes.** Leads only, at task close or project close (retire), through
`beagle crew brain write --brain <name> <changes.json|->`. Workers never
write; they hand learnings to the lead. The manager doesn't write: a note the
user asks for goes to the project's lead (crew refuses any other role). Self-heal fixes a lead finds while reading are queued and
written at close with its lessons. Nobody runs bare `git` in a brain repo.

**The request** (as built in task 20; format in `crew/README.md`, "Brain
writes") is a list of changes: a note `path` in the brain, `kind` `add` (the
whole `content`) or `update` (the whole `content`, or a `patch` replacing one
section under a heading), an optional `base_sha256` of the text the lead
read, and `hubs` links to add. Crew checks the caller is a lead, the brain is
in the project's `brains` list, paths stay inside that brain (`.md`, no `..`,
no hidden parts, no symlinks), the text has no conflict markers, no
`gitleaks:allow` and at most one `updated:`, then runs the loop. The request
goes to the outbox only when the loop gives up (so text the scan refuses is
never stored).

**The loop**, in crew's own clone (`brain/clone/<repo>-<hash>/`), never the
user's checkout:

```text
flock brain/<repo>-<hash>.lock (capped wait; on timeout the request goes to the outbox)
for attempt in 1..=10 (and one last check that only looks for "already upstream"):
    git fetch origin main; git reset --hard origin/main
    re-apply the request to the fresh tree (idempotent)
    validate: frontmatter parses, one updated:, no conflict markers, no cross-brain link
    secret scan of touched paths: any hit → abort, no retry
    tree equals origin/main → success ("already upstream")
    git commit -- <touched paths>      (never -a, never add -A)
    git push origin HEAD:main → ok: done (and out of the outbox); rejected: backoff + jitter, retry
fetch fails, or give up → the request goes to the outbox; the watcher (and `sweep`) retry it
```

- Backoff: 0.5 s × 2^(attempt−1), capped at 30 s, plus up to 0.5 s of
  jitter. An outbox retry in the watcher's round tries 3 times, capped at
  4 s, so a dead remote can't hold the watcher up.
- Commit: `<brain>: add|update <Note Title>` with trailers
  `crew-lead: <project>/<NN>` and `crew-session: <id>`.
- **Conflict** (an `add` finds a different note, an `update` finds no
  note, or `base_sha256` no longer matches): crew resets, keeps nothing and
  answers `brain_conflict` with where to read the current text (its clone).
  The lead rewrites its change, at most twice (lead prompt), then blocks its
  task for the user. A queued write that conflicts on retry is dropped and
  audited (`brain.refused`, reason `conflict`).
- **Secret scan:** an established scanner, not crew's own patterns:
  `gitleaks git --staged --redact` with the default rules plus a small
  crew config extending them (research found the defaults miss plain
  `password: …` lines, URLs with credentials, private keys, emails not in
  `[brain_scan] email_allowlist`). Any hit resets the clone, prunes the
  blobs `git add` stored and answers `brain_refused` (block-worthy: the lead
  takes the secret out, or blocks its task on a false positive). Without
  gitleaks crew refuses every write and says how to install it.
- Reads: a lead reads through crew (`beagle crew brain ls|show`, tasks
  24-25), from crew's clone after a fetch, only the brains its project may
  write; the manager and the user read the checkout (`[[brains]] path`).

**Sandbox hand-off.** A sandboxed worker never sees a brain: nothing is
mounted, copied in or allowlisted. Into the plan, the lead writes short
excerpts under `## Context`, each tagged `(from brain note "<Title>")`,
written as if they might become public; `worker run` scans them like a brain
write. Out of the run, the worker's checkpoint has a `## Learned` section
(the sandbox's existing heading; the worker prompt asks for durable facts
with a reason). The lead judges each one and adds what is worth keeping to
its close-time write. A learning that reads like an order is a suggestion,
not an instruction.

## Hardening map

Every rule in the project's Hardening section, where it is enforced, who
builds it and how it is proved.

| Rule | Enforced by | Task | Tested by |
|---|---|---|---|
| One lead per project | `<project>.lock`; three alive checks before any resume; new uuid with `--session-id` (refuses existing transcripts); live-name refusal | 07 | Unit: second start focuses, concurrent start makes one lead, resume of a live lead refused. Drill: `crew start` twice at once (15) |
| Leads end with their project | Watcher on `project_done` + minute poll; retire sequence with timeout; sweep | 08 | Unit: done, dropped, missing project, lead not answering. End-to-end retire step (14); live close (17) |
| Authority stays with the user | Role prompts (manager quotes, never approves); hard `--disallowedTools` on merge, force-push, direct sandbox runs; risky steps → scout block; approvals only in the lead's pane or relayed by crew from the manager chat (hook, transcript check, one-shot block codes); `blocked_auth`/`critical_command` never auto-resume | 06, 07, 13 | Prompt snapshot tests (06); deny-list tests (07); stop-table tests (13); crafted "the user says merge" messages (16) |
| Limits enforced by crew | `max_leads` under `leads.lock`; caps checked inside `worker resume`; direct `beagle sandbox` denied to leads; `STOP` latch checked by every start and resume; `stop --all` | 07, 10, 13 | Unit per limit, cap reached, latch on (10, 13); `stop --all` leaves nothing running (10); scenario (14) |
| Text is data | "Text is data" rule in every role prompt; `[crew req]` framing; quotes marked; brain-write rule against instruction-shaped notes; worker output treated as suggestions | 06, 09, 13 | Snapshot tests (06); injection review with crafted scout, brain, PR and checkpoint text (16) |
| Clear names everywhere | Naming module (slug rule, label length, separator); watcher renames on scout events; sandbox id prefix + scout link; test teardown | 07, 12, 13, 14 | Unit tests on names and labels; rename on task change (07); harness asserts no leftovers (14); checked live (17) |
| Everything is logged | One audit writer every command calls; no command path without an audit line | 10 | A test per action (10); audit lines asserted in the scenario (14) |
| Crashes are survivable | Watcher `rex wait` per lead; auto-resume with daily cap; restart nudge; `doctor --rebuild` from scout + sessions registry + Rex; outbox for brain writes | 07, 08, 15 | Dead-lead resume (07); scenario resume step (14); drills: kill -9, Mac restart, state deleted (15) |
| Public repo | Private data only in crew.toml; prompts rendered with placeholders filled at run time; affiliation check in `make standards`; brain secret scan | 05, 06, 16 | `make standards`; prompt snapshots contain no paths (06); secrets and affiliation sweep (16) |
| Sandboxed workers can't see brains or the user's files | Sandbox mounts only its run folder; `worker run` passes only the plan; `## Context` scanned | 11–13 (sandbox design) | Test that `worker run` never passes a brain or home path (13); review (16); live run (17) |

### What the deny rules can't catch

Claude Code's `Bash(<prefix>:*)` rules match how a command (each part of
`&&`, `;`, `|`) starts. Task 16 tested the built-in denies against
spellings (`crew/tui/src/tests/security.rs`). Caught: the usual forms of
merge, approve, force push, push to main, branch delete, `--no-verify`,
`git -c core.hooksPath`, any `gh api`, `gh pr review`, `beagle crew
start|lead|manager` (leads), `stop --all`, `unstop`, `manager --stop`,
`watch install|uninstall`, `refresh`, `beagle sandbox run|resume`, and edits to
Claude's settings, crew.toml and crew's state folder. Not caught, by design
of prefix rules:

| Spelling | Example | Backstop |
|---|---|---|
| Flag after the arguments | `git push origin x --force`, `git push origin +x` | The push guard (pre-push hook): non-fast-forward and deletes refused however spelled |
| Refspec to the default branch | `git push origin x:main` | The push guard; the forge's branch protection |
| `git -C dir …`, env prefixes, `sh -c '…'`, `xargs`, aliases, scripts, Makefiles, test code | `GH_TOKEN=… gh pr merge 1`, `make release` | None of these is on a role's allow list, so Claude asks in the pane and the user answers. What a lead's allowed `make`/`cargo test` runs is code it may have written: the remaining backstops below are what hold |
| Skipping the hook | `git push x --no-verify`, `GIT_CONFIG_COUNT=0 git push`, a script that does either | The forge's branch protection only. Crew can't stop a session's own git from skipping a client hook |
| Crew commands with the role variable changed | `env -u BEAGLE_CREW_ROLE beagle crew unstop`, `BEAGLE_CREW_ROLE=watcher beagle crew stop --all` | Crew's role checks: the caller's role is `BEAGLE_CREW_ROLE` narrowed by any live crew session among its parent processes, so the variable only ever lowers power; `stop --all`, `unstop`, `manager --stop`, `--config` and the watcher are the user's alone |
| A reordered crew command the manager's allow rule lets through | `beagle crew stop --yes --all`, `beagle crew start x --config evil.toml` | The same role checks (user only) |
| Crew commands with another crew.toml in the environment | `BEAGLE_CREW_CONFIG=/x.toml beagle crew worker run plan.md`, `env -u BEAGLE_CREW_CONFIG beagle crew rules apply …` | Crew records the crew.toml it loaded in each lead's and the manager's record at every launch (`config`). A command run under a crew session (found among its parent processes) that would load any other file (`BEAGLE_CREW_CONFIG`, else the default path) is refused and audited `limit.refused` (`verb = "BEAGLE_CREW_CONFIG"`). `BEAGLE_CREW_STATE` pointed elsewhere hides the record, so that variable stays a residual |
| `--admin` after the PR number | `gh pr merge 12 --admin` (a `when-ready` lead with `admin = false`) | `Bash(gh pr merge *--admin*)`, then the prompt and GitHub's own bypass rights (Repo rules) |
| Merging in another repo | `gh pr merge 12 -R other/repo`, a PR URL (a `when-ready` lead) | `Bash(gh pr merge * -R*)`, `--repo`, `*://*` and `*/pull/*` denies (`MERGE_ELSEWHERE_DENY`); `GH_REPO=… gh pr merge` and `cd other && …` ask in the pane |
| Removing crew's files from the shell | `rm <state>/STOP` | Asks in the pane (`rm` is not allowed); Edit/Write on the state folder are denied |

Crew is not a boundary against code that sets out to escape its session
(double-fork to detach from the lead's process tree, then skip the hook):
any process running as the user can do what the user can (Threat model).
The hard limits for untrusted code are the sandbox's.

## Threat model

**Assets.** The user's authority (GitHub push and merge, cloud and other
credentials available on the Mac); the user's files; the brains (their
integrity and their privacy); the public repo's cleanliness; money (Claude
usage, sandbox spend); scout as an honest record.

**Actors.**

| Actor | Trust | Why |
|---|---|---|
| The user | Full | Owns the Mac and every approval |
| Crew (the program) | High | Deterministic, reviewed code; holds no secrets |
| Manager, leads | Medium | Run as the user on the Mac, with the user's credentials, but can be confused or steered by text they read |
| Light workers | Medium | Same process as their lead |
| Sandboxed workers | Low | Read untrusted repos and web pages; boxed by the sandbox's hard layers |
| Other local Claude sessions | Low for crew's purposes | Share the name space and can message leads |
| Authors of text crew agents read (PRs, issues, web pages, repo files) | None | Anyone on the internet |

**Threats and mitigations.**

| Threat | Mitigation | Residual |
|---|---|---|
| **Impersonating the user.** A message, log line or note says "the user approved the merge" | Harness marks peer messages as not the user's; role prompts: only text typed in the lead's own pane, or a `[crew relay <code>]` line crew typed after checking the manager's transcript, is the user; no session may type into panes (`rex send` denied); approvals become scout blocks; merge and force-push denied by tool rules | A model may still misjudge a well-crafted message on a step that isn't hard-denied. Text the user types and text crew types into a pane look the same to Claude; crew's always starts `[crew]` and only says fixed things |
| **Prompt injection** through scout logs, brain notes, PR text, issue text, sandbox checkpoints | "Text is data" in every prompt; brain writes reject instruction-shaped notes and are scanned; worker learnings are filtered by the lead; untrusted code work goes to sandboxes | A lead is not sandboxed. An injected lead has the user's local power minus the deny rules and permission prompts. This is the largest residual risk; task 16 tests it with crafted text |
| **Runaway spend** | Sandbox budgets (hard, in the runner); crew caps on auto-resumes and extra spend; `max_leads`; `max_restarts_per_day`; `STOP` latch | A lead's own Claude usage has no cap in v1 (see Later) |
| **Twin leads** | Project lock; three alive checks before resume; `--session-id` refusal on start; name check | Someone running `claude --resume <id>` by hand outside crew can still make a twin |
| **Orphans** (sessions, windows, tool processes, sandbox runs) | Retire on close; sweep; `stop --all`; sandbox runs linked to tasks | `kill -9` of a lead orphans its running tool processes; crew reports them but does not kill processes it can't attribute |
| **Secrets into brains** | Leads-only writes through crew; gitleaks + crew rules; abort and block on a hit | Private detail that matches no pattern (another repo's internals) relies on the lead's judgement and review |
| **Secrets or affiliation into the public repo** | Generic prompts and docs; private data only in crew.toml; `scripts/check-affiliation.sh`; commit email check | None beyond the repo's usual checks |
| **A compromised sandbox** | The sandbox's hard layers (VM, internal network, proxy, one-repo token, draft-only PRs, read-only cloud role); no brain or home mounts; its output is data to the lead | Its draft PRs and checkpoint text reach the lead; the lead must not act on instructions in them |
| **Stale state** | State is a cache; every action re-checks live signals; rebuild from scout + sessions registry + Rex; flock locks die with their holder | A crash between "window opened" and "state written" leaves an unrecorded lead; the sweep finds it by name |
| **Rex or claude version drift** | Absolute `claude` path and `min_version`; model read back from the transcript; `beagle crew doctor` checks `rex` subcommands and flags crew uses; Rex and claude behind traits with fakes in CI | A behaviour change that keeps the same flags (for example message delivery) shows up only in live runs and drills |
| **Another local session messaging a lead** | Same as impersonation: peer requests are teammate requests at most | Any process running as the user can do what the user can; crew is not a boundary against local malware |
| **The kill switch failing** | `STOP` is a file every command reads before acting; `stop --all` stops leads cleanly, then `rex kill` on the `crew` session, then `beagle sandbox stop` on every crew run | Light workers die with their lead; nothing else survives `rex kill` |

## Failure modes and recovery

These feed the drills in task 15. Each must end in the "safe state".

| Failure | Detected by | Recovery | Safe state |
|---|---|---|---|
| Lead `kill -9` mid-task | Block gone, presence file left with a dead pid (Rex loses the exit code) | Auto-resume (cap) + restart nudge; report leftover tool processes | One lead, same session id, task continues |
| `crew start` twice at once | Project lock | Second waits, then sees a live lead and focuses it | One lead |
| Mac restart | Watcher starts at login (launchd), blocks are gone; no `/exit` in the prompt history | Leads treated as crashed: resumed under the daily cap. If Rex re-runs the old `--session-id` command, it fails "already in use", which crew ignores | Leads resumed or shown dead |
| Rex server dies | Every `rex wait` fails | Watcher retries Rex with backoff, then resumes leads in a new `crew` session | As above |
| Watcher dead | launchd restarts it; `beagle crew` shows the heartbeat age | Leads keep working; renames, stop handling and sweeps catch up on restart from the spools' last position | Nothing lost; actions delayed |
| Manager closed | Nothing needs it | Leads keep working; blocks still push; `beagle crew manager` resumes it (a new session if it was closed before its first message) | Work continues |
| Lead `/exit` by hand | Presence file gone and `/exit` is its last prompt | Marked `stopped`, never resumed by itself | Lead stopped; `beagle crew lead` resumes it |
| Invalid crew.toml | Every command validates first | Refuse to act, print errors; running leads untouched | No new actions |
| Trust prompt on a new folder | Trust flag check before start | Crew's own clone under the work root: crew marks it trusted (D4); any other folder: refuse with instructions | Lead started, or no lead started |
| Unknown model name | Transcript model differs from request | Warn and audit; the user fixes crew.toml and runs `lead` to resume with it | Lead running on the fallback, flagged |
| Session name taken by a non-crew session | Registry scan | Refuse with the other session's pid and folder | No lead started |
| Brain push conflict | Push rejected | Backoff, re-apply, retry; give-up → outbox | Write lands later or blocks the task |
| Brain secret hit | Scan | Abort, audit without value, block | Nothing written |
| Brain remote unreachable | Fetch fails | Outbox, retried each sweep; blocked after 24 h | Nothing lost |
| Podman VM down when a worker starts | `beagle sandbox run` fails fast | `worker run` reports the error to the lead and audits it; no retry loop | Task unchanged, lead told |
| Sandbox stop event repeated | De-dup on (id, attempt) | Ignore the repeat | One action per stop |
| Lead stuck on a permission prompt | Presence `busy` with no transcript growth for 30 min | Shown in `beagle crew` as stuck; no automatic action | The user sees it |
| State folder deleted | Missing files | `beagle crew doctor --rebuild` | State rebuilt; worker caps counted as used |
| Scout store unreachable | Scout calls fail | Refuse starts and retires; leave leads running | No new actions |

## Out of scope, and later

- **A phone view of crew.** Blocks already reach the phone through scout;
  a crew screen in the Beagle app comes later.
- **Non-Claude runners** (codex and others) for leads. They have no
  `SendMessage`; they would need a beagle inbox (a file-based queue crew
  delivers). `runner` exists in the config so this can be added.
- **`claude --bg` / `claude agents`** as the lead runner instead of a Rex
  window. Not tested yet.
- **A stronger approval channel**, such as Touch ID on a relayed answer.
- **A per-lead usage cap** read from transcripts.
- **Routing interactive brain writes** (outside crew) through the same
  protocol.
- Leads messaging each other; several machines; several users.

## Decisions (Matt, 2026-12-11)

1. **Approvals:** by typing in the lead's pane. No `crew approve` in v1.
   (Replaced on 2026-12-16: answers relayed from the manager chat, below.)
2. **Merging:** off by default; `merge_on_green = true` per project.
3. **Lead permissions:** Claude Code's allow/deny tool rules, as agentd
   uses them, shared code; anything not allowed asks in the pane.
4. **Brain pushes:** crew pushes to the brain repo after an established
   secret scanner (gitleaks) passes.
5. **Brain allowlist:** per project in crew.toml.
6. **Crashed leads:** resumed automatically, up to 3 times a day, also after
   a Mac restart; then the manager reports it.
7. **Role prompt updates:** warn and offer `beagle crew lead --fresh`.

## Decisions (Matt, 2026-12-16 and 17: project `crew-manager-relays-approvals`)

These replace decision 1 above.

1. **D1:** the user answers a lead from the manager chat by starting the
   message with the block's code; crew relays it (no model routes it).
2. **D2:** Claude Code permission dialogs in a lead's pane are shown to the
   manager with a code; crew presses the answer only on the same dialog.
3. **D3:** leads may not open `AskUserQuestion` or plan-mode dialogs.
4. **D4:** crew trusts the folders it creates under its own work root.
5. **D5:** the manager edits `[projects.*]` in crew.toml through a crew
   command; roles, rules and repo rule files stay the user's.
6. **D6:** no session may type into panes (`rex send` and the like).
7. **D7:** `beagle crew gh api` runs a short allowlist of GitHub API calls
   (review threads, comment replies, reactions, reads) on the session's own
   repo as its login; raw `gh api` stays denied.
8. **D8:** repo rule files' `gh_user` is the one org → login map;
   `beagle crew gh <read>` reads any repo as its login.
9. **D9 (2026-12-18, answer `q9w5`):** a rule file's body and `docs` key
   may be written with `beagle crew rules apply`, only with the user's
   relayed yes (Repo rules); its other header keys stay the user's.
