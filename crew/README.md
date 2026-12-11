# crew

`beagle crew` gives you one chat to talk to, the **manager**, and runs a
**lead** (a long-lived Claude Code session) for every open scout project,
in that project's folder. Leads hand pieces of work to **workers**:
subagents inside the lead, or `beagle sandbox` runs for code changes.
Crew itself is a program, not an agent: it starts every session with the
right model, folder and tool rules, watches them, and enforces the limits.

crew ships inside the one `beagle` binary; it has no release of its own.

> **Status: in progress.** Built so far: the config file and the tool
> rules. Starting leads, the manager, and workers come next. The design:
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

## Code

| Path | What |
|---|---|
| `tui/src/cli.rs` | Argument parsing (pure) |
| `tui/src/config/` | crew.toml types, defaults, `load`, and validation (`check.rs`) |
| `tui/src/rules.rs` | A session's tool rules |
| `tui/prompts/` | The role prompt templates |
| `tui/src/prompts/` | Rendering them (`render`, `write_for_launch`) |
| `tui/src/tests/` | CLI, config, rules and prompt tests (`snapshots/`: the rendered prompts) |
