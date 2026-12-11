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

## Code

| Path | What |
|---|---|
| `tui/src/cli.rs` | Argument parsing (pure) |
| `tui/src/config/` | crew.toml types, defaults, `load`, and validation (`check.rs`) |
| `tui/src/rules.rs` | A session's tool rules |
| `tui/src/tests/` | CLI, config and rules tests |
