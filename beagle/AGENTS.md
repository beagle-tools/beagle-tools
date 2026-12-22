# AGENTS.md — beagle (the `beagle` command)

Read [`../AGENTS.md`](../AGENTS.md) and
[`../docs/CODING_STANDARDS.md`](../docs/CODING_STANDARDS.md) first.

## What it is

The crates (members of the repo-root cargo workspace) that build the
single `beagle` binary — the one
binary users install (`brew install beagle-tools/tap/beagle`, see
[`README.md`](README.md)). Each tool is a library crate; this crate
(package `beagle-cli`, at `beagle/`) links them all and dispatches `beagle <tool> …` to
the tool.

| Tool | Crate | Where it lives |
|---|---|---|
| `agent` | `agentctl` (`agentctl::beagle::run`: the `beagle agent` name and a bare-command default of `top`; agentctl runs `agenttop` as `top` and `agentd` as `daemon run`) | `../agent/tui` (`src/beagle.rs`), over `../agent/{daemon,lib/*}` — which also build the standalone binaries until they are retired |
| `crew` | `beagle-crew` | `../crew/tui` (the manager, leads, workers, watcher, kill switch and audit; user guide `../crew/README.md`) |
| `digest` | `beagle-digest` (lib `digest`) | `../digest/tui` |
| `rca` | `beagle` (renamed `beagle-rca` in `Cargo.toml`), plus `beagle-agentd` for `beagle rca agentd` (routed in `tools.rs`: the daemon depends on rca, so rca can't link it) | `../rca/tui`, `../rca/daemon` — also build the standalone binaries until they are retired |
| `recap` | `beagle-recap` | `../recap/tui` |
| `sandbox` | `beagle-sandbox` | `../sandbox/tui` (plans, the agent image, runs and their TUI, network and auth; user guide `../sandbox/README.md`) |
| `scout` | `beagle-scout` | `../scout/tui` |
| `serve` | `beagle-serve` | `serve/` — the tools' stores as a read-only HTTPS JSON API ([`../docs/serve-api.md`](../docs/serve-api.md)); it reads each store through that tool's crate |
| `server-mode` | `beagle-server-mode` | `../server-mode/tui` (CLI only, macOS) |
| `standup` | `beagle-standup` | `../standup/tui` |
| `tandem` | `tandem-cli` (linked through `run_as("beagle tandem", …)`) | `../tandem/tui` — also ships inside the Tandem app |

A tool that lives with its own app is a path dependency in the root
`Cargo.toml`'s `[workspace.dependencies]`. A change to it releases `beagle`
too ([`../docs/RELEASING.md`](../docs/RELEASING.md)), and its own app's
gate (`make check-rca`, `make check-tandem`, `make check-agent`) still
applies.

**Daemons are `beagle` too.** Every long-running service is a subcommand,
and the unit it installs runs this binary: `beagle agent daemon install`
writes a launchd unit for `<beagle> agent daemon run`, `beagle rca agent
install` a launchd/systemd unit for `<beagle> rca agentd run`. Both take
the running binary's path through `beagle_utils::paths::stable_exe`, so a
Homebrew keg path never lands in a unit (it would break on upgrade). Only
the desktop apps stay separate.

## The tool contract

A tool crate exposes, from its `lib.rs`:

```rust
/// One line for `beagle help`.
pub const ABOUT: &str = "…";
/// Run with the arguments AFTER the tool's name; `--help` must work.
pub fn run(args: Vec<std::ffi::OsString>) -> std::process::ExitCode;
```

To add a tool: create `<tool>/tui/` at the repo root (`docs/LAYOUT.md`),
add it to the root `Cargo.toml` and as a dependency here, and add one entry
to `TOOLS` in `src/tools.rs` (alphabetical). A tool never reads
`std::env::args` itself, so it behaves the same standalone and under
`beagle`. Its help and hints say `beagle <tool> …`.

Tools keep their own on-disk formats, config files and environment
variables. Shared helpers belong in `../utils` (std-only `beagle-utils`, or
`utils/tui` for terminal UI pieces), not copied between tools.

## The binary's own commands

`src/main.rs` answers these before looking up a tool, so no
tool may be named after one:

- `help [tool]`, `version` / `--version` (version plus release target, or
  "source build").
- `update [--version X.Y.Z] [--check]` and `version list`
  (`selfupdate/`): the `beagle-cli-vX.Y.Z` releases, through
  `beagle_utils::update` and `beagle_tui::version_picker`. A Homebrew
  install runs `brew upgrade beagle-tools/tap/beagle`; a source build
  prints the `cargo install` that rebuilds it. Release CI marks release
  builds with `BEAGLE_RELEASE_TARGET`; anything without it is a source build.
- `setup [--yes] [--skip <id>] [--only <ids>]` (`setup.rs`): every tool's
  one-time install steps (rca skills, scout skills, the crew skill —
  `crew-skills` replaces a symlink at `~/.claude/skills/crew` with a copy,
  never writing through it —, scout hooks, the scout store), each run through the tool's own command and skipped when already
  in place. `beagle update` runs the new binary's `setup --only
  rca-skills,scout-skills,crew-skills` afterwards, after restarting a loaded `beagle
  serve` agent, agentd and rca agent daemon onto the new binary (each also
  notices by itself when its binary changes: `beagle_utils::binwatch`). A tool with a new install step adds
  it to `STEPS`.
- `doctor`: old standalone binaries (`scout`, `recap`, `standup`,
  `agentctl`, `agenttop`, `agentd`, another `beagle`) still on `PATH`, and
  (macOS) whether the `beagle serve` launchd agent is running — both fail
  it, except an agent left down by `beagle server-mode` while server mode
  is off (`Status::ServerModeOnly`, `beagle_serve::launchd`) — and, when it is installed, whether the macOS
  firewall lets the phone reach it (`beagle_utils::firewall`, through
  `beagle_serve::service::firewall`: no entry for serve's binary, or a
  Block one, fails; entries of beagle versions that are gone only warn),
  and whether push is set up (a warning),
  plus setup checks that only warn (`health.rs`: `gh` signed in,
  agent services still running a retired binary, `tmux`, skills, scout
  hooks), and exposure warnings (`beagle_utils::exposure`, macOS: SSH
  password logins, TCP listeners beyond loopback and Tailscale, firewall
  stealth off, Screen Sharing / Remote Management, a pairing token older
  than 90 days by `serve.toml`'s `token_created`). `beagle server-mode`
  shows the same warnings (`beagle_utils::exposure::gather`). It also
  warns when lid sleep is disabled (`pmset` `SleepDisabled 1`) while
  server mode is off (`beagle_server_mode::lid_warning`). The push
  check reads the Keychain non-interactively
  (`beagle_serve::secrets::Keychain::non_interactive`), so doctor never
  hangs on a Keychain dialog.
- `events emit` (`events.rs`): writes one event to
  `events/<tool>.jsonl` for `beagle serve` to push, for a tool with no
  crate here (Rex, from a Claude Code hook). The record shape and append
  are `beagle_utils::events`; the tool/kind check and default text are
  `beagle_serve::push::emit` (`../docs/serve-push.md`, "Rex"). An event
  for a tool that is turned off is dropped (exit 0).
- `features [list|on|off|sync] [--dry-run] [--force] [--json]`
  (`features/`): the only writer of `features.toml`, under
  `$XDG_STATE_HOME/beagle/features/features.lock`. The registry, the
  file, the on/off rules and the JSON are `beagle_utils::features`. A
  switch also moves the tool's background parts (`parts.rs` says what they
  are, `steps.rs` does it): `off` runs the tool's own uninstall for each
  installed launchd unit, `beagle scout hook uninstall`, and moves its
  skills (`Skill::ALL` paths) to `<state>/parked/<tool>/`, recording that
  in `<state>/<tool>.json`; `on` undoes exactly what the record says. Each
  step is a child `beagle` with `BEAGLE_FEATURES_STEP=1` (the gate lets it
  through; `host.rs`), run before `save` on off and after it on on. Off
  refuses live work (`busy.rs`: agentd runs of the tool's jobs, live
  sandbox runs, live crew sessions; code `feature_busy`) unless `--force`,
  which never kills anything. `sync` reapplies the file to every tool.
  Nothing is deleted. The dispatcher's gate (`features/gate.rs`) refuses
  an off tool (exit 1, naming `beagle features on <tool>`), except `beagle
  scout hook` (quiet exit 0) and the launchd daemons, which wait until the
  tool is on (`idle.rs`, every 30 s) so KeepAlive doesn't respawn them;
  `help.rs` leaves off tools out of `beagle help` with one `Off: …` line;
  `setup` (and so `update`) skips an off tool's steps; `doctor` skips its
  checks and warns when an off tool's parts are back (`health::drift`).
  agentd reads the file each tick and skips jobs whose `feature:` is off
  (`agent/docs/manifests.md`). `beagle serve` (`serve/src/features.rs`)
  re-reads it when it changes: an off tool's routes answer `404
  feature_off`, its pushes are dropped and the notification catalog hides
  it; `GET /v1/features` is the document and `PUT /v1/features/{tool}`
  runs `<beagle> features on|off <tool> --json` as a child.

**Tools never update themselves under `beagle`.** One tool's download
would replace every other tool in the binary, so under `beagle` a tool has
no `update` (or `version list`): they are usage errors (exit 2) that name
`beagle update` (rca's `run`, tandem's `run_as`).

**One CLI shape.** Every tool, under `beagle`:
- answers `help` / `-h` / `--help` with its help and `version` / `-V` /
  `--version` with `beagle <tool> <beagle's version>` — `main.rs` answers
  these (`shared.rs`) before the tool sees them;
- takes `--root DIR` / `--root=DIR` before or after its subcommand (when it
  has a store);
- prefixes errors with `beagle <tool>: ` and exits 2 on a usage error
  (unknown command, word or flag), 1 on a failure.

## Commands

```sh
make check-beagle     # from the repo root: fmt, clippy, test, doc
cargo run -p beagle-cli -- help
cargo run -p beagle-cli -- rca list --root ../rca/examples
```

## Releases

`beagle` releases as `beagle-cli-vX.Y.Z` (tarball `beagle-cli-<target>.tar.gz`
holding `beagle`; formula `beagle`). The version is the
`[package] version` of every crate in `scripts/set-version.mjs`'s `CRATES`
(this crate, `serve/`, and each tool's crate); CI stamps them (and their
root `Cargo.lock` entries) with `scripts/set-version.mjs` (tested by
`scripts/set-version.test.mjs`, run by `make test-scripts`) and never
commits the result. See [`../docs/RELEASING.md`](../docs/RELEASING.md).
