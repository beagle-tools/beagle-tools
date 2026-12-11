# crew

`beagle crew` gives you one chat to talk to, the **manager**, and runs a
**lead** (a long-lived Claude Code session) for every open scout project,
in that project's folder. Leads hand pieces of work to **workers**:
subagents inside the lead, or `beagle sandbox` runs for code changes.
Crew itself is a program, not an agent: it starts every session with the
right model, folder and tool rules, watches them, and enforces the limits.

crew ships inside the one `beagle` binary; it has no release of its own.

> **Status: in progress.** Built so far: the config file, the tool rules,
> the role prompts and a lead's lifecycle (`start`, `lead`, `stop`,
> `ready`). The watcher, the manager and workers come next. The design:
> [`docs/design.md`](docs/design.md); the research behind it:
> [`docs/research/`](docs/research/).

## crew.toml

`~/.config/beagle/crew.toml` sets each role's runner, model and effort, the
brains, the project folders and the limits. Crew never writes it. Unknown
keys are errors; missing ones take safe defaults (no sandbox auto-resume,
no extra spend, three leads, no brain writable unless listed). The full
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
  (`projects["<folder or one above>"].hasTrustDialogAccepted`) and refuses
  an untrusted folder, telling you to run `claude` there once. It never
  answers the dialog for you; if the dialog shows anyway, crew closes the
  window and says so.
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

## Code

| Path | What |
|---|---|
| `tui/src/cli.rs` | Argument parsing (pure) |
| `tui/src/config/` | crew.toml types, defaults, `load`, and validation (`check.rs`) |
| `tui/src/rules.rs` | A session's tool rules |
| `tui/src/names.rs` | Slugs, `lead-<project>`, window labels, the current task |
| `tui/src/state.rs` | The state folder: lead records, locks, `STOP`, ready marks |
| `tui/src/ports.rs` | The `Rex`, `Host` and `Scout` traits crew drives |
| `tui/src/system/` | Their real versions: the `rex` CLI, this machine, `beagle scout` |
| `tui/src/lead/` | `start`, `lead`, `stop`, `ready` (`Crew`); `launch.rs`, `stop.rs`, `pane.rs` |
| `tui/prompts/` | The role prompt templates |
| `tui/src/prompts/` | Rendering them (`render`, `write_for_launch`) |
| `tui/src/tests/` | CLI, config, rules, prompt and lifecycle tests (`fakes.rs`: fake Rex, host and scout; `snapshots/`: the rendered prompts) |
