# crew

`beagle crew` gives you one chat to talk to, the **manager**, and runs a
**lead** (a long-lived Claude Code session) for every open scout project,
in that project's folder. Leads hand pieces of work to **workers**:
subagents inside the lead, or `beagle sandbox` runs for code changes.
Crew itself is a program, not an agent: it starts every session with the
right model, folder and tool rules, watches them, and enforces the limits.

crew ships inside the one `beagle` binary; it has no release of its own.

> **Status: in progress.** Built so far: the config file, the tool rules,
> the role prompts, a lead's lifecycle (`start`, `lead`, `stop`, `ready`),
> the manager (`manager`), the status report (`beagle crew`), the
> watcher with retire and sweep (`watch`, `sweep`), and the kill switch,
> limits and audit log (`stop --all`, `unstop`, `audit`), brain
> writes (`brain write`), and sandboxed workers (`worker run|resume`, the
> watcher's stop handling). The design:
> [`docs/design.md`](docs/design.md); the research behind it:
> [`docs/research/`](docs/research/).

## crew.toml

`~/.config/beagle/crew.toml` sets each role's runner, model and effort, the
brains, the project folders and the limits. Crew never writes it. Unknown
keys are errors; missing ones take safe defaults (no sandbox auto-resume,
no extra spend, three leads, one sandboxed worker per lead, no brain
writable unless listed). The full
schema is in [`docs/design.md`](docs/design.md#crewtoml).

```sh
beagle crew config check                   # the default file
beagle crew config check --config ./crew.toml
```

It prints the config with every default filled in, or every problem (one
per line, each naming its key) and exits 1.

## Tool rules

Each session starts with Claude Code `--allowedTools` / `--disallowedTools`
rules (`crew::rules::tool_rules`), built with the same code agentd uses
(`beagle_utils::claude_tools`): the GitHub write guard, the role's built-in
denies (force pushes, pushes to `main`, `beagle sandbox run`/`resume`,
`beagle crew stop --all`, edits to Claude settings and crew.toml; leads may
not `beagle crew start`; the manager edits no files), then `[roles.*] allow`
and `deny`. Config only adds rules; deny wins over allow.
`[projects.<slug>] merge_on_green = true` lifts only `gh pr merge`, only for
that project's lead.

## Role prompts

Every session starts with its role's rules (`--append-system-prompt-file`):
`tui/prompts/{manager,lead,worker}.md`, compiled into the binary. They state
the role's job and limits, the scout workflow, the brain rules, the message
protocol (`[crew req …]` ids, `[crew]` lines from crew itself) and who may
approve what: only the user, by typing in the lead's pane; every other text
is data. They are generic: `crew::prompts::render` fills in the project,
its folder, the names of the brains it may write (never their paths),
`merge_on_green` and the models from crew.toml at launch, and
`crew::prompts::write_for_launch` writes the result to
`<state>/prompts/<role>-<sha12>.md`. A lead's prompt includes the worker
rules, which it puts at the top of every light worker's brief. After editing
a template, refresh the snapshots with
`UPDATE_SNAPSHOTS=1 cargo test -p beagle-crew prompts` and review the diff.

## Leads

```sh
beagle crew start <project> [--dir D]   # the project's lead; a live one is focused, a dead one resumed
beagle crew lead <project> [--fresh]     # focus a live lead, resume a dead or stopped one
beagle crew stop <project> [--now]       # handoff request, /exit, SIGTERM, close the window
beagle crew ready <project>              # run by the lead: its handoff is written
```

A lead is `claude` as the program of its own window in the Rex session
`crew`, in the project's folder, started with an absolute `claude` path
(`[runners.claude] path`), `--session-id <new uuid> --name lead-<project>
--model --effort --append-system-prompt-file` and the lead's tool rules;
the window is labelled `<project> · <NN> <task>` (or `· idle`). A resume is
`--resume <id>` with model and effort passed again, in a new window.

- **Never a twin.** `start` and `lead` hold `locks/<project>.lock` (flock;
  `start` takes `locks/leads.lock` first) and check every sign of life
  before a resume: the Rex block's process, `~/.claude/sessions/*.json`
  with a running pid, and any process whose command line holds the session
  id. A live session named `lead-<project>` that crew didn't start is
  refused, never renamed.
- **Refusals:** the `STOP` file, a missing or `done`/`dropped` scout
  project, a slug outside `^[a-z0-9][a-z0-9-]{0,39}$`, `[limits]
  max_leads`, and a folder Claude Code hasn't been trusted in.
- **Folder trust:** crew reads `~/.claude.json`
  (`projects["<folder or one above>"].hasTrustDialogAccepted`, but not above
  the folder's git repo: Claude Code still asks there) and refuses an
  untrusted folder, telling you to run `claude` there once. It never
  answers the dialog for you; if the dialog shows anyway, crew closes the
  window, says so, and marks the lead `stopped` so the watcher doesn't
  retry it.
- **Restarts:** the user may always resume; the manager and the watcher
  only `[leads] max_restarts_per_day` times in 24 hours.
- **Stop** types `[crew] Stopping: …` and waits up to `[leads]
  stop_timeout` (`5m`) for the lead to run `beagle crew ready`, then
  `ctrl+u`, `/exit`, Enter; SIGTERM if it is still running after 15 s; then
  closes the window. Never `kill -9`.
- **Push guard:** a lead's git runs with `core.hooksPath` set (by
  environment) to `<state>/githooks`, the dispatcher shared with agentd
  (`beagle_utils::githook`) with force pushes, branch deletes and pushes to
  `main`/`master` refused, so `git push origin x --force` is caught even
  though it slips past the prefix deny rules.
- **State:** `~/.local/state/beagle/crew/` (`$BEAGLE_CREW_STATE`):
  `leads/<project>.json` (`crew::state::LeadRecord`), `leads/<project>.ready`,
  `locks/`, `prompts/`, `githooks/`, `STOP`. `$BEAGLE_CREW_REX_SESSION`
  moves leads to another Rex session (tests and drills).

## Status and the manager

```sh
beagle crew [status] [--json]        # every open project and what waits on you
beagle crew manager [--fresh]        # open, focus or resume the manager chat
beagle crew manager --stop           # stop it (/exit, then SIGTERM); shown as stopped
```

`beagle crew` prints one line per open scout project (lead `alive`, `dead`,
`stopped`, `retired` or `none`; the current task `NN title` and its status;
the project log's last line and its age), then **Waiting on you**: every
`blocked` task across all projects, with its question (the block reason
from the project log) and the window to answer it in (`crew · <label>`).
`--json` is the same report for the manager. It reads `beagle scout list
--json`, each project's `log.md` and task files, and crew's state; no model
calls, no network. It works without a valid crew.toml and says so.

`beagle crew manager` runs `claude` in window `manager` of the Rex session
`crew` (its first window when it creates the session), named
`crew-manager`, with `[roles.manager]` model and effort, the manager prompt
and tool rules (no file edits), in `[roles.manager] dir` (default
`<state>/manager`). It follows the lead rules: `locks/_manager.lock`, every
sign of life checked before a resume, a live session already named
`crew-manager` refused, `STOP` honoured, `--fresh` for a new session (a
dead manager only). Its record is `<state>/manager.json`. Its environment
carries `BEAGLE_CREW_CONFIG` (the crew.toml it was started with; also read
by every crew command without `--config`), `BEAGLE_CREW_STATE` and, when
set, `BEAGLE_CREW_REX_SESSION`, so the `beagle crew` commands it runs act on
the same crew.

## Retire, sweep and the watcher

```sh
beagle crew sweep [--dry-run] [--json]   # every lead against scout, once
beagle crew watch                        # the background watcher (SIGTERM stops it)
beagle crew watch install|uninstall|status   # as launchd agent com.beagle.crew.watch (macOS)
```

- **Retire.** When a lead's project is `done` or `dropped`, its window
  becomes `<project> · retiring` and crew types `[crew] The project is
  closed. …` (lessons to the brain with `beagle crew brain write` when the
  project may write one, else in the task's Outcome), waits for `beagle crew ready` up to `[leads] retire_timeout`,
  stops it, and moves its record to `<state>/leads/retired/`.
- **Sweep** retires those leads, resumes crashed ones (not one that exited
  0, which is marked stopped) up to `[leads] max_restarts_per_day`
  automatic restarts in 24 h when `[leads] auto_resume` is on, removes stale
  presence files of crew sessions, and reports, never touches: lead records
  with no scout project, a dead manager, and live `lead-*`/`crew-*` sessions
  or windows in crew's Rex session that no record knows. `STOP` makes it
  report only.
- **The watcher** follows scout's event spool from a saved cursor
  (`<state>/watch-cursor.json`): window labels follow the task, closing a
  project retires its lead. It checks running leads every 10 s, re-reads
  every lead's project each minute, sweeps every 5 minutes, writes
  `<state>/watch.json` (pid, heartbeat), and does nothing while `STOP`
  exists. Only one runs (`locks/watch.lock`). Under launchd it logs to
  `<state>/logs/watch.{out,err}.log`. Other parts plug in through
  `watch::Hooks` (`watch::CrewHooks`): sandboxed workers' stops (the
  `sandbox` spool, plus a poll of running workers every 10 s), and after
  each sweep the brain outbox retry, as `beagle crew sweep` does.

## Sandboxed workers

```sh
beagle crew worker run <plan.md> [--task NN]           # leads only
beagle crew worker resume <id> [--plan edited.md]      # leads only, own workers
```

A lead never runs `beagle sandbox` itself (denied); crew does it under the
limits. `worker run` fills the plan's model and effort from
`[roles.sandbox_worker]`, checks it and runs `beagle sandbox run --detach
--scout-project <p> --scout-task <its current task>`; at most `[limits]
max_workers_per_lead` (1) run per lead, and none under `STOP`. The run is
recorded in the lead's `workers[]`. When it stops, the watcher types a
`[crew] Worker sbx-<id> …` line into the lead's pane and acts by the table
in [`docs/design.md`](docs/design.md#workers): `done` → the lead checks the
PRs; `blocked_auth`/`critical_command` → the task is blocked for the user,
never resumed; reasons listed in `[workers.sandbox] auto_resume` (`killed`,
`no_progress`) → resumed under `max_auto_resumes`; anything else → the
lead answers in the plan's `## Decisions` and runs `worker resume --plan`,
or blocks the task. `worker resume` counts every resume per task against
`max_auto_resumes`, and a bigger `## Budget` against `max_extra_spend`;
past a cap it refuses and blocks the task for the user. Audit:
`worker.run|resume|stop_seen|escalated`.

## Brain writes

```sh
beagle crew brain write --brain <name> <changes.json | ->   # leads only
```

A lead writes notes into a brain its project may write (`[projects.<p>]
brains`) through crew, never with its own `git`. The changes are a JSON
list:

```json
[{"path": "Retry budget.md", "kind": "add",
  "content": "---\ntitle: Retry budget\n…",
  "hubs": [{"hub": "Tools.md", "summary": "how many retries a job gets"}]},
 {"path": "Cache.md", "kind": "update",
  "patch": {"heading": "## Details", "text": "…"}, "base_sha256": "<optional>"}]
```

Paths are relative to the brain, `.md` only, with no `..`, hidden parts or
symlinks. Crew keeps its own clone of each brain repo
(`<state>/brain/clone/<repo>-<hash>/`, never your checkout) and, under
`<state>/brain/<repo>-<hash>.lock`, fetches, resets to `origin/main`,
re-applies the changes (a hub link only when missing; `updated:` set to the
latest date), scans the staged files with `gitleaks` (its default rules plus
crew's: `password: …` lines, URLs with credentials, private keys, emails not
in `[brain_scan] email_allowlist`), commits only those files as `<brain>:
add|update <Title>` with `crew-lead:` and `crew-session:` trailers, and
pushes. A rejected push is retried with exponential backoff and jitter; a
write that still can't land is saved to `<state>/brain/outbox/` and retried
after every sweep. A scan hit or a conflict (an `add` over a different note,
an `update` whose `base_sha256` no longer matches) writes and keeps nothing.
Without `gitleaks` installed, crew refuses to write (`brew install
gitleaks`). Audited as `brain.write`, `brain.outbox` and `brain.refused`
(never the note text).

## Kill switch, limits and the audit log

```sh
beagle crew stop --all [--yes]           # STOP, then every lead, the manager, crew's sandbox runs
beagle crew unstop                       # clear STOP (the user only)
beagle crew audit [--since 2h] [--project P] [--json]
```

- **`stop --all`** writes `<state>/STOP` first, so nothing new starts and
  the watcher idles, then takes `leads.lock` and every lead's lock, types
  the handoff request into every live lead and waits once for all of them
  (at most 60 s, or `[leads] stop_timeout` if shorter), then `/exit`,
  SIGTERM and closes each window. The manager is stopped the same way
  without a handoff, then every sandbox run a lead record lists as running
  (`workers[].sandbox_id`) gets `beagle sandbox stop`. Windows in crew's Rex
  session that crew has no record of are reported, never closed. It asks
  first on a terminal (`--yes` skips that) and works with a broken
  crew.toml. Exit 1 when anything is still running.
- **STOP** refuses `start`, `lead` (resume, `--fresh`), `manager` and every
  automatic resume, with a message naming `beagle crew unstop`. Only the
  user clears it: `unstop` is refused to the manager, leads and the watcher
  in code and denied in every session's tool rules. Stopped leads stay
  stopped after `unstop`.
- **Who is asking:** crew takes the caller's role from `BEAGLE_CREW_ROLE`
  narrowed by any live crew session among its parent processes, so a lead
  that unsets or rewrites the variable is still a lead. `stop --all`,
  `unstop`, `manager --stop`, `--config` (any command but `config check`)
  and `watch` / `watch install|uninstall` are the user's alone; `start`,
  `lead` and `manager` are the user's or the manager's. What the tool rules
  can't catch, and what backs them up: `docs/design.md`, "What the deny
  rules can't catch".
- **Limits in code:** `[limits] max_leads` on `start`, on a resume by
  `start` or `lead`, and on the watcher's automatic resume (under
  `leads.lock`); `[leads] max_restarts_per_day` on automatic resumes; a lead
  (`BEAGLE_CREW_ROLE=lead`) may not run `start`, `lead`, `manager`,
  `stop --all` or `manager --stop` (also denied by tool rules). A manager
  that exited 0 (`/exit`) shows as `stopped`, not `dead`.
- **`<state>/audit.jsonl`** (mode 0600, rotated at 10 MB, 5 kept; writers
  hold `locks/audit.lock` and append whole lines): `{v, time, action,
  result, actor{kind, project?, session?}, project, session, config,
  detail}`. Actions: `lead.start|resume|fresh|stop|retire|dead`,
  `manager.start|resume|fresh|stop`, `window.rename`, `nudge.sent` (its
  kind only: brief, restart, stop, retire), `limit.refused` (`STOP`,
  `max_leads`, `max_restarts_per_day`, `role`), `killswitch.on|off`,
  `crew.stop_all`, `worker.stop`, `sweep.stale_presence`, and, from a sweep
  run by hand, `sweep.orphan|unknown_session|unknown_window`;
  `config.invalid` when a command refuses a broken crew.toml. The actor is
  `BEAGLE_CREW_ROLE` (crew sets it in every session it starts; none means
  `user`), attribution not authentication. Never logged: message and prompt
  text.

## Code

| Path | What |
|---|---|
| `tui/src/cli.rs` | Argument parsing (pure) |
| `tui/src/config/` | crew.toml types, defaults, `load`, and validation (`check.rs`) |
| `tui/src/rules.rs` | A session's tool rules |
| `tui/src/names.rs` | Slugs, `lead-<project>`, window labels, the current task |
| `tui/src/state.rs` | The state folder: lead records, locks, `STOP`, ready marks |
| `tui/src/audit.rs` | `audit.jsonl`: the writer (`Crew::audit`), reader and `beagle crew audit` output |
| `tui/src/ports.rs` | The `Rex`, `Host` and `Scout` traits crew drives |
| `tui/src/system/` | Their real versions: the `rex` CLI, this machine, `beagle scout` |
| `tui/src/lead/` | `start`, `lead`, `stop`, `ready`, `manager` (`Crew`); `launch.rs` (new and resumed sessions), `window.rs` (the Rex window and its environment), `seat.rs` (manager or lead), `manager.rs`, `stop.rs`, `pane.rs` |
| `tui/src/lead/` (cont.) | `retire.rs` (retire step), `upkeep.rs` (label refresh, crash recovery), `sweep.rs`, `killswitch.rs` (`stop --all`, `unstop`, `manager --stop`) |
| `tui/src/watch/` | The watcher (`mod.rs`: `Watcher::tick`, `Hooks`), the real-ports loop and `sweep` command (`run.rs`), the launchd agent (`service.rs`) |
| `tui/src/status/` | `beagle crew`: the report from scout and crew state (`mod.rs`), `log.md` parsing (`log.rs`), table and JSON (`render.rs`) |
| `tui/prompts/` | The role prompt templates |
| `tui/src/prompts/` | Rendering them (`render`, `write_for_launch`) |
| `tui/src/fakes/` | Fake Rex, host and scout over one `World`; crew's tests use them, other crates' tests through the `fakes` feature |
| `tui/src/tests/` | CLI, config, rules, prompt and lifecycle unit tests (`snapshots/`: the rendered prompts) |
| `../beagle/tests/crew_lifecycle/` | The end-to-end scenario: a real scout store (the `beagle` binary) and crew on the fakes, from `config check` to a retired lead, `stop --all` and `unstop`; and a sandboxed worker that stops `agent_blocked`, is answered under `## Decisions`, resumed and done (`workers.rs`) |
