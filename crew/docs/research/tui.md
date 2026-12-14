# Research: what the crew TUI reuses, and what data it is missing

Scout task `crew-tui` 01, 2026-12-14. Read from the code at `b9d6898` (the
sandbox TUI, the scout TUI, `beagle-tui` in `utils/tui`, and crew's own
`status`, `state`, `lead`, `worker` and `audit` modules), plus one read-only
`beagle crew --json`. Paths are relative to the repo root; line numbers are
from that commit.

## Summary

- **Copy the sandbox TUI's shape.** A pure `App::apply(Action) -> Effect`, a
  thin impure shell that runs effects, a 250 ms input poll and a 2 s refresh,
  confirm overlays, and screens tested as plain text from ratatui's
  `TestBackend`. It is the closest relative: a live list of things that run,
  with a detail view and stop/resume keys.
- **Build it inside the crew crate** (`crew/tui/src/tui/`), not as a new crate.
  `with_crew()` and `authority::caller()` are private to it, and every action
  the TUI needs is already a `pub fn` on `lead::Crew`.
- **`beagle crew` with no arguments already means `status`**
  (`crew/tui/src/cli.rs:135`). Open the TUI only when stdin and stdout are
  terminals, exactly as sandbox does (`sandbox/tui/src/lib.rs:79`); otherwise
  print the table as today. `beagle crew status` and `--json` don't change.
- **Crew may not link scout or sandbox** (`docs/LAYOUT.md` rule 4: nothing in
  one tool's folder depends on another's). It already shells out to
  `beagle scout list --json`; the TUI keeps reading other tools through their
  CLIs and files.
- **Two hard problems:** `Crew::status()` and every lead action shell out and
  block (seconds for status, up to minutes for start and stop), and
  `RealHost::notify` writes to stderr. Both must run on a background thread,
  with a `Host` wrapper that sends notices to the footer.
- **Data gaps:** the STOP latch, the watcher's heartbeat, each lead's sandbox
  workers, every sandbox run, lead details (model, effort, restarts), more
  than one log line, transcript paths, and permission prompts waiting in a
  lead's pane. Each is listed below with where it would come from.

## The sandbox TUI (`sandbox/tui/src/tui/`)

| File | Owns |
|---|---|
| `mod.rs` | The impure shell: `main()` (`ratatui::try_init`/`restore`), the loop, `execute(Effect)`, `spawn`/`reap` of background jobs, the pager hand-off |
| `app.rs` | Pure state (`App`) and `apply(Action) -> Effect`; `Effect` = None, Quit, Reload, Spawn(Job), Scout, Copy; `Confirm{title, body, job}` |
| `data.rs` | Pure disk reads into view models (`Row`, `Detail`); clock and pid-alive check injected as `fn` pointers |
| `view.rs` | The list, the confirm overlay, footer, help; the rounded `pane()` block; hint strings per screen |
| `detail.rs` | The open run: tab line, overview (status, PRs, checkpoint, log tail), traffic |
| `keys.rs` | `Action`, `map_key(KeyEvent) -> Action`, the `HELP` sheet |
| `confirm.rs` | `ask_stop`, `ask_resume`, `ask_net`: set `confirm`, or refuse in the footer |
| `traffic.rs` | An incremental tail of an append-only file (offset, partial line, truncation reset, 2000-line cap) |

**Loop** (`mod.rs:84`). Each pass: set `half_page` from the height, draw
everything, `event::poll(250ms)`. A key goes to the help sheet if it is open,
else to the confirm overlay, else to `app.apply(map_key(key))`. `refresh()`
runs every 2 s, or at once when `reap()` sees a background job finish.
`refresh()` keeps the cursor on the same id across reloads. No file watching.

**Actions run the same binary.** A confirmed `Job{what, args}` is spawned as
`current_exe() <args>` with stdin null and output to a log file; the footer
shows Busy while it runs and the log's last line when it ends
(`mod.rs:165-206`). The stated reason: the TUI never blocks on a long stop,
and it does exactly what the command line does.

**Tests.** `apply` returns effects that tests assert on without running them,
so there are no fakes: press keys, check `app.confirm`, then check that
`confirm_key(Some(true))` returns `Effect::Spawn(job)` with the expected args
(`actions_tests.rs`). Screens are drawn on `TestBackend` and compared as
trimmed text, either whole (`tests.rs`, the list) or with `contains` (detail).
`keymap_tests.rs` walks `beagle_tui::keymap::STANDARD` with an exhaustive
`match`, so a new standard key fails to compile until every TUI handles it.

## The scout TUI (`scout/tui/src/ui/`, `transcript*/`)

- **Split:** `ui/mod.rs:144` `App` (store, screen, focus, tab, selections,
  scroll, follow, help, status, `SideResize`); `ui/view/` draws; `ui/keys.rs`
  `handle_key -> Flow`. Resize mode and help get first claim on a key, then
  global keys, then the screen's.
- **Refresh:** a notify watcher on the store root, filtered (`event_loop.rs:169`)
  to skip `sessions/`, `*.cursor`, `*.lock` and temp files. Without the filter
  it reloaded constantly, because those files change on every agent command.
- **Session tab:** a background thread runs `transcript::etl` about once a
  second for sessions attached to working tasks. It finds
  `~/.claude/projects/*/<id>.jsonl`, appends new complete lines to a cache,
  cuts each task's slice, and writes `<scout project>/sessions/<id>.<task>.log`
  as ANSI. The tab only reads that `.log` (last 1000 lines) and parses the
  ANSI. Scout's Claude hooks also run `etl` on each event.
- **Store API:** `Store::list`, `project`, `Project::{working, waiting,
  next_todo, handoff}` are `pub`, but crew can't link them (rule 4). Crew has
  its own readers: `system/scout.rs` (`list --json`, `attach`, `block`),
  `status/log.rs` (the `log.md` tail), and task titles in `status/mod.rs`.

## `beagle-tui` (`utils/tui`)

Has: `chrome` (help sheet, `Tone`, footer), `widgets` (`LIST_HIGHLIGHT`,
spinner, `border_style`, `centered`, `truncate`), `keymap` (the `STANDARD`
table, a test spec, not a dispatcher; users can't rebind keys anywhere),
`pane_resize::SideResize` (the required `w` key for a side pane), `markdown`,
`wrap`, `ansi::{to_text, strip}`, `DocView`, `watch::{watch_dir, drain}` (no
path filter), `config::AppDirs`, `clipboard`, `links`, `fuzzy`.

Lacks: terminal init/restore, a header or tab bar, a confirm dialog, a theme,
and a shared `TestBackend` render-to-string helper. Each TUI writes its own.

`crew/tui/Cargo.toml` has no `ratatui`, `crossterm` or `beagle-tui` yet; all
three are workspace dependencies.

## Crew's data today

**`Crew::status()`** (`crew/tui/src/status/mod.rs:128`) returns
`Status{note, manager, projects, waiting_on_you, warnings}`:

- `SeatView{state: alive|dead|stopped|retired|none, pid, session_id, window}`
- `ProjectRow{project, title, status, tasks_closed, tasks_total, lead, task,
  last_log}`; `task` is the lowest-numbered working, blocked or waiting task
- `Waiting{project, task, question, asked, lead, go_to}`: scout `blocked`
  tasks only

It reads `<state>/manager.json`, one `beagle scout list --json`, and per open
project `<state>/leads/<p>.json`, the last 256 KB of `log.md` and task front
matter. Liveness is checked live per lead, never cached: `rex block call …
process`, `kill -0`, `~/.claude/sessions/*.json`, `ps`, `pgrep`, and for a
dead lead `rex wait` and `~/.claude/history.jsonl`. The whole `--json` took
0.29 s with 11 projects. `Status` is `Serialize` only.

**Ports.** `ports.rs` has `Rex`, `Host` (clock, processes, presences,
`notify`, sandbox calls) and `Scout`; `fakes/` has one shared `World` behind
`FakeRex`, `FakeHost`, `FakeScout` that records `focused`, `typed`,
`terminated` and so on. `Crew` holds `&dyn` ports, so it is not `Send`: a
background thread must build its own `Crew`.

**Actions** are `pub fn` on `Crew`, each returning `Result<Vec<String>, String>`:
`start(project, dir)`, `lead(project, fresh)` (focus, resume, or `--fresh`),
`stop(project, now)`, `ready`, `stop_all`, `unstop`, `manager(fresh)`,
`stop_manager`, `sweep`. They don't print or prompt, but:

- they block: start waits up to 30 s for Claude and 5 min for the folder-trust
  click; stop waits `[leads] stop_timeout` then 15 s twice; `stop_all` up to
  60 s;
- `RealHost::notify` is `eprintln!` (`system/host.rs:263`), used for "click
  Yes" during start; it would tear a raw-mode screen;
- `catch_interrupts` installs signal flags;
- the `stop --all` y/N prompt lives only in the CLI
  (`killswitch_cli.rs`); `stop_all` and `unstop` refuse unless the actor is
  the user.

**Rex.** Each `LeadRecord` stores `rex: {session_id, window_id, block_id}`
and `window_label` (`state.rs:307`); the manager's record too.
`Rex::focus_window` runs `rex window focus -s <sid> <wid>`, and `Crew::lead(p,
false)` on a live lead focuses it and refreshes the label. `Rex::capture`
(`rex capture --trim`) can give a pane preview.

**Audit.** `<state>/audit.jsonl`, rotated to `.1`–`.5` at 10 MB. `Line{v,
time, action, result, actor, project, session, config, detail}`.
`audit::read` loads every file whole; `audit::query(Filter{since, project})`.

## Data gaps and where each would come from

| Gap | Where it would come from |
|---|---|
| STOP latch, who and when | `StateDir::stop_latched()` and the `<state>/STOP` file |
| Watcher alive | `<state>/watch.json` `heartbeat_unix` plus a pid check; not `watch::service::status`, which runs `launchctl` |
| A lead's sandbox workers | `worker::workers(&lead_record)` (from `extra["workers"]`), then `Host::sandbox_state(run_dir)` for status, PRs, checkpoint |
| Light workers (subagents) | Nothing records them. Options: the lead's transcript (Agent tool calls), or `ListAgents`-style presence files. Leave out of v1 |
| Every sandbox run, not just crew's | No JSON source (`beagle sandbox ls` has no `--json`). Read `~/.local/state/beagle/sandbox/*/state.json` as JSON, or add `sandbox ls --json` |
| Lead model, effort, restarts, started | In `LeadRecord`, not in `Status`; read the record directly |
| More than one log line | `status::log::tail` is private; make it `pub(crate)` and return N lines |
| A lead's transcript | `Host::transcript_exists` returns only a bool; add a helper that returns `~/.claude/projects/*/<session>.jsonl` |
| Live session view | See below |
| Permission prompts waiting in a lead's pane | Not detected. `Rex::capture` plus a match on Claude's prompt text; fragile, so a later task |
| Change notification | None; poll every 2 s off the UI thread. `beagle_utils::events` spools are an option later |
| Non-blocking actions | A job thread per action, or spawn `current_exe() crew …` like sandbox |

### The live session view: two ways

1. **Read scout's rendered log.** `<scout project>/sessions/<id>.<task>.log`
   is already ANSI; render it with `beagle_tui::ansi::to_text`. No new shared
   code, but the file is fresh only while scout's hooks or the scout TUI run
   `etl`.
2. **Move transcript parsing into `utils/`.** `Entry`, `parse_line`,
   `find_transcript` and the incremental `sync` depend only on `serde_json`
   and `beagle-utils`, apart from scout's error type; the timeline renderer is
   tangled with scout's task slicing.

Recommendation: start with (1) plus a "jump to the lead's window" key, which
shows the real live session; move to (2) only if (1) is stale in practice.
Task 02 decides.

### Actions: library call or subprocess

Sandbox spawns `current_exe()`. For crew that has a catch: a spawned `beagle
crew lead <p>` runs as a *new* process whose actor is decided by
`authority::caller()` (`authority.rs:9`): `BEAGLE_CREW_ROLE`, narrowed by
the crew sessions among its parent processes. From the user's own pane that
should still be the user, but task 06 must check it. Calling
`Crew` methods on a job thread keeps the actor exact and is testable with the
fakes, but needs the `Host` wrapper for `notify` and signals.

Recommendation: library calls on a job thread, with a `Host` wrapper that
forwards `notify` to the footer, tested against the fakes. Keep the sandbox
pattern for opening a sandbox run (`beagle sandbox` with the run selected, or
its log in a pager).

## Reuse list

From the sandbox TUI (copy, adapting names):

- the `App` / `Action` / `Effect` / `Job` / `Confirm` types and `confirm_key`
- the loop: `try_init`/`restore`, 250 ms poll, help → confirm → apply order,
  periodic `refresh()` that keeps the cursor on the same id
- `pane()`, `draw_confirm`, `clamp_add`, the pager hand-off
- the `traffic.rs` incremental tail, for a lead's `log.md` and `audit.jsonl`
- tests: the `screen()` `TestBackend` helper, key-press action tests, the
  keymap test over `STANDARD`
- the TTY guard in `lib.rs`

From `beagle-tui`: `chrome::{draw_help, draw_footer, Tone}`,
`widgets::{LIST_HIGHLIGHT, spinner, centered, truncate, border_style}`,
`pane_resize::SideResize` (if the detail is a side pane), `ansi::to_text`,
`markdown::to_text` (task handoffs), `clipboard::copy`, `keymap` (tests).

From crew: `Crew::status()`, `StateDir` (`read_lead`, `read_manager`,
`stop_latched`), `worker::workers`, `Host::sandbox_state`, `audit::query`,
`Rex::focus_window`, every `Crew` action, and the `fakes` for action tests.

Worth moving into `beagle-tui` later (not needed to start): terminal
init/restore with suspend, a confirm overlay, a render-to-string test helper.
Each TUI copies these today.

## Open questions for task 02

- Does `rex window focus` on session `crew` bring that session to the front
  when the TUI runs in a different Rex session or tab?
- Is a spawned `beagle crew …` from the TUI's pane classified as the user by
  `authority::caller()`?
- Live session: scout's rendered log, or shared transcript code?
