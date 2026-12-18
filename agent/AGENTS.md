# AGENTS.md — agent (agentd, `beagle agent`)

Read [`../AGENTS.md`](../AGENTS.md) and
[`../docs/CODING_STANDARDS.md`](../docs/CODING_STANDARDS.md) first. This file
holds only what is specific to `agent/`.

## What it is

A local orchestrator for scheduled and on-demand AI coding agents, modelled
on Kubernetes:

| Kubernetes | Here | Meaning |
|---|---|---|
| Namespace | project (a directory of manifests) | A group of related agents |
| Workload | agent (`AgentSpec`, one YAML file) | Prompt + runner + schedule |
| Pod | run (`Run`) | One execution of an agent |
| Container | tmux session `agentd-<run id>` | The process doing the work |

Four tools share one state store:

- **`agentd`** — the daemon ("kubelet"). Each tick: reconcile manifests into
  the store, schedule due cron runs, spawn pending runs in tmux, monitor
  running ones, prune expired logs.
- **`agentctl`** — kubectl-style CLI: `apply`, `get`, `run`, `kill`, `status`,
  `attach`, `logs`, `resume`, `errors`, `examples list|install` (the
  `examples/` projects, compiled in by `tui/src/examples/files.rs`), and
  `-j <job> -p k=v` to start a job with checked params.
- **`agenttop`** — live TUI, jobs → runs → logs: watch, run, resume, attach,
  kill, read logs. Its keys follow the shared beagle TUI keymap
  (`docs/CODING_STANDARDS.md` "Terminal UIs") except `w` (a step's
  write-up; no pane resize), and it draws its `?` sheet and footer with
  `beagle_tui::chrome`. `keys.rs` maps keys and holds the `?` rows,
  `input.rs` applies them without a terminal (effects run in `lib.rs`),
  and `tests/keymap.rs` walks the standard.
- **Agentdesk** (`desktop/`) — the Tauri desktop view of the same store; see
  [`desktop/AGENTS.md`](desktop/AGENTS.md).

`scripts/agentman` (bash) wires which manifest roots the machine uses;
`scripts/build-notifier.sh` builds the branded notifier apps.

### How users run it: `beagle agent`

The three crates are **library entry points** (`run_as(program, args)`),
linked into the unified `beagle` command as
`beagle agent …` ([`../beagle/AGENTS.md`](../beagle/AGENTS.md)) through
agentctl's `beagle` module (`tui/src/beagle.rs`: the name and
the bare-command default):

- agentctl owns the surface. `top` runs agenttop and `daemon run` runs
  agentd, so `beagle agent` alone covers CLI, TUI and daemon (bare
  `beagle agent` opens the dashboard). Standalone `agentctl top` /
  `agentctl daemon run` work the same.
- Each `main.rs` is a thin wrapper for the standalone binaries, still
  released as the deprecated `beagle-workflows` formula until it is removed.
- Hints name the command the user has: `agent_core::ctl::name()` is
  `agentctl` or `beagle agent`, set once by `agentctl::run_as`. Never
  hard-code `agentctl` in a user-facing string.
- Under `beagle`, `daemon install` writes a unit running
  `<stable beagle path> agent daemon run` (`launchd::HOSTED_DAEMON_ARGS`).
  Whether a daemon is running is read only from the heartbeat in the state
  dir in use (`agent_core::daemon::status`), never by process name: a
  daemon for another state dir does not serve this one's runs.
- Runs get `$AGENTD_CTL`: the control command from the daemon's own install
  (`<beagle> agent`, or the sibling `agentctl`), worked out in
  `agentd/src/ctlcmd.rs`. Scripts start child runs with
  `${AGENTD_CTL:-agentctl} run …`, never a bare `agentctl` (a `beagle`-only
  install has none).

## Layout

```
lib/core            agent-core, the shared lib: types, manifest loading, Store (SQLite),
                    lineage/pipelines, transcript prettifying, paths, tmux,
                    purpose (job-purpose.md), resume, errscan, repotrace,
                    daemon (heartbeat), ui (ui.yaml), guard (agentd.yaml)
daemon/             agentd, the daemon (reconciler, scheduler, spawner, monitor,
                    retention, notify, caps, gitguard, runscript/runenv =
                    the shell a run gets; ghaccount = the run's GitHub
                    account from ~/.config/beagle/github.toml (GH_TOKEN,
                    data/<run>/github-account); sandbox/ = `runner: sandbox`:
                    the plan, `beagle sandbox run|resume`, exit codes)
tui/                agentctl, the CLI (`beagle agent` runs it)
lib/top             agenttop, the TUI (ratatui; `beagle agent top`)
desktop/            Agentdesk — its own cargo workspace + pnpm package
examples/demo/      an example project — real manifests usually live
                    elsewhere and are linked in by agentman
examples/baseline/  upkeep jobs for any machine (scripts only; tested by
                    lib/core/tests/baseline_*.rs)
examples/recap/     PR recaps for `beagle recap`: a script gate + a claude
                    writer (tested by lib/core/tests/recap_example.rs)
examples/pr-review/ PR reviews into `beagle tandem`: a script gate (skips,
                    add --no-kick, claim, facts, guides) + a read-only
                    claude reviewer + pr-approve, the one step with
                    allow_github_writes (tested by
                    lib/core/tests/pr_review_{example,gates,approve}.rs)
docs/               user reference: manifests.md (every field, params, run
                    env), configuration.md (paths, config files, flags, guards)
deploy/             launchd plist template for the daemon
assets/notify/      notification icons; one notifier app is built per png
```

## Invariants

- **The daemon is the single writer of run state.** agentctl, agenttop and
  Agentdesk only create pending runs and mark runs Killed — explicit user
  actions — and never talk to the daemon directly. Everything else (start,
  finish, usage, events) is written by agentd.
- **State lives in SQLite** at `$AGENTD_STATE_DIR` →
  `$XDG_STATE_HOME/agentd` → `~/.local/state/agentd` (`state.db`, plus
  `logs/`, `worktrees/`, `data/<run id>/` for passing data between DAG
  stages). WAL mode: one writer, many readers; one `Store` per thread.
- **Manifests are the desired state.** Default root
  `~/.config/agentd/manifests` (override `$AGENTD_MANIFESTS_DIR`); each
  subdirectory is a project with an optional `project.yaml` and one YAML per
  agent. Paths in a manifest resolve relative to it; `~` expands. Every job
  (an agent no sibling triggers, or `entrypoint: true`) needs
  `<project>/jobs/<job>/job-purpose.md` or it does not load
  (`agent_core::purpose`).
- **Config is not manifests.** `~/.config/agentd/` (`$AGENTD_CONFIG_DIR`)
  holds `ui.yaml` (`ticket_url`, `investigations_dir`, `hidden_projects` —
  one reader, `agent_core::ui::UiConfig`) and `agentd.yaml`
  (`protected_orgs` for the git guard, `agent_core::guard`). Both ignore
  unknown keys and default to empty: the git guard then protects
  `main`/`master` on every remote (`protected_orgs` only narrows it), and
  no investigations dir exists unless configured. Never hard-code an org,
  tracker or path a user would configure.
- **Agents cannot write to GitHub on their own.** Besides the push guard,
  every run gets the `gh` shim (`daemon/assets/gh-shim.sh`,
  installed to `<state>/lib/ghguard/`) first on PATH, and Claude runs get
  `gitguard::GH_WRITE_DENY` in `--disallowedTools`: no `gh pr merge`, no
  `gh pr review --approve`, no non-GET `gh api`. The only opt-out is the
  manifest's `allow_github_writes: true`; never add an env switch.
- **Data dirs live a week; logs 4h.** A step's data dir is its handover, so
  `agent_core::resume` (agentctl `resume`, agenttop `R`, Agentdesk
  Restart…) only works while its parent's dir exists. Evidence events
  (`state`, `result`, `ERROR`) also stay a week for `agentctl errors`.
- **Manifests use `serde(deny_unknown_fields)`.** A manifest using a field
  the running daemon predates is rejected and its agent silently dropped from
  the store on the next tick. So `make install` always restarts the daemon
  (`make restart-daemon`); never install without it. Brew installs restart
  with `beagle agent daemon restart` (`make restart-daemon` only finds a
  `~/.cargo/bin` agentd).
- **tmux sessions are targeted by exact name** (`=name`) through
  `agent_core::tmux` — tmux's default prefix match can hit the wrong run.
- **Killing the daemon is safe.** Runs live on in tmux; the startup recovery
  pass finalises anything that ended while it was down, and the monitor
  resumes each log just past the lines already ingested, so events written
  during the gap still reach the feed.

## Concurrency model

Synchronous throughout: no async runtime. agentd is a single-threaded loop
(`run_tick` every `--tick-seconds`, default 5). Concurrency between runs comes
from tmux processes, not threads; per-agent `max_concurrent` and
`concurrency: forbid|allow` gate how many run at once, and `caps.rs` caps the
machine (5 model runs, 20 script runs). Agentdesk adds one
poller thread with its own `Store`.

## Commands (from `agent/`)

```sh
make install          # cargo install agentd/agentctl/agenttop + restart daemon
make install-daemon   # first-time launchd setup: `agentctl daemon install`
make restart-daemon   # launchctl kill + kickstart com.agentd.daemon, verified
make check            # delegates to the repo root's `make check-agent`
```

Deploying the daemon: `beagle agent daemon install|restart|uninstall` (or `agentctl daemon …`)
(`tui/src/daemon.rs`, pure parts in `launchd.rs`). The binary
embeds `deploy/com.agentd.daemon.plist` (a template with `__PROGRAM_ARGUMENTS__`,
`__CARGO_BIN_DIR__`, `__LOG_DIR__` placeholders), `assets/notify/*.png` and
`scripts/build-notifier.sh`, so a brew or tarball install needs no
checkout — keep it that way: anything the setup reads from the repo at run
time breaks brew users. A Homebrew Cellar path is mapped to the stable
`<prefix>/bin` so the unit survives `brew upgrade`. `KeepAlive` only
revives a crashed daemon, so a clean exit stays down until kickstarted.
`daemon restart` registers the unit again (bootout + bootstrap, as
`install` does, `tui/src/unit.rs`): after an upgrade a plain kickstart can
leave launchd at exit 78 `EX_CONFIG`. The daemon itself watches its binary
(`daemon/src/upgrade.rs`) and hands over to `daemon restart` between ticks;
`beagle update` restarts a loaded unit at once.
Daemon logs: `~/Library/Logs/agentd/agentd.{out,err}.log`.

Notifications prefer `terminal-notifier` (icons) and fall back to
`osascript`. macOS only shows the sending app's own icon, so after adding a
png to `assets/notify/` re-run `beagle agent daemon install` (or
`scripts/build-notifier.sh`); a test fails until the new png is embedded.
agentd looks for its stock icons next to the manifests repo, then in
`<state dir>/assets/notify/` (where `daemon install` unpacks them).

## Testing

Strategy and rules: [`../docs/TESTING.md`](../docs/TESTING.md). Specific
to this app:

- **Rust:** unit tests beside the code; the crates' integration-style tests
  live in each crate's `src/tests/`. Anything touching launchd, tmux or
  the network stays a thin shell over a pure, tested function.
- **Agentdesk e2e** (`desktop/e2e/*.spec.ts`, `pnpm e2e`): Playwright drives
  the real React frontend in Chromium, served by `vite --mode e2e` on port
  1431. In that mode `src/main.tsx` dynamically imports
  `src/e2e/mockIpc.ts`, which answers every Tauri command from
  `src/e2e/fixtures.ts` — a small in-memory agentd (`trigger_job` enforces
  required params and queues a pending run; calls are recorded on
  `window.__agentdeskE2E.triggers`). `?update=X.Y.Z` makes the updater
  report an update. The import sits behind `import.meta.env.MODE === "e2e"`,
  which vite inlines, so production bundles contain no fixtures — keep any
  new mock code behind that same branch. A new IPC command needs a mock
  answer, or the specs touching it get `null`.
- `scripts/set-version.test.mjs` (node:test) runs from Agentdesk's `test`
  script.

## Releases

Merging to `main` with release-relevant changes under `agent/` (not
`*.md` or `docs/`) cuts `beagle-workflows-vX.Y.Z` (patch by default;
`release:minor` / `release:major` PR labels bump more) — see
[`../docs/RELEASING.md`](../docs/RELEASING.md). One version covers all of
`agent/` (release app `workflows`): release CI runs `node scripts/set-version.mjs X.Y.Z` from
`agent/`, which stamps the `[package] version` of `tui/`, `daemon/` and `lib/*`
(members of the repo-root cargo workspace), `desktop/Cargo.toml`'s
`[workspace.package] version`, their entries in the root `Cargo.lock` and
`desktop/Cargo.lock`, and Agentdesk's `package.json` and `tauri.conf.json`
(never committed). The release ships:

- `beagle-workflows-<target>.tar.gz` (agentd, agentctl, agenttop) for
  aarch64/x86_64-apple-darwin → the `beagle-workflows` brew formula
  (deprecated: `deprecate!` in its template points at `beagle`);
- `Agentdesk-macos-{arm64,x64}.dmg` plus signed updater bundles and
  `latest.json`, mirrored to the rolling `beagle-workflows-latest` release
  that Agentdesk's updater polls and the `beagle-agentdesk` cask installs.

Agentdesk's in-app version list (`src-tauri/src/commands/updates.rs`) shows
only `beagle-workflows-v*` releases that carry a `latest.json`.

The unified `beagle` command compiles `tui/`, `daemon/`, `lib/`, `deploy/`,
`assets/notify/`, `examples/` and `scripts/build-notifier.sh` in, so a
change to any of them also releases `beagle-cli-v*`
([`../docs/RELEASING.md`](../docs/RELEASING.md)).
