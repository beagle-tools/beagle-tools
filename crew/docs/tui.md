# The crew TUI: screens and keys

`beagle crew` on a terminal opens a live screen of the whole crew. With no
terminal (a pipe, a script, the manager) it prints the status table as
today; `beagle crew status` and `--json` never open the TUI. What it reuses
and why: [`research/tui.md`](research/tui.md).

Everything refreshes every 2 s on a background thread; the screen never
waits on Rex or scout. Every action that changes something asks first,
runs on a background thread, shows `⟳` in the footer while it runs, and is
written to crew's audit log like the same command typed in a shell.

Built from this design in scout project `crew-tui` (tasks 04–07); how to use
it is in [`../README.md`](../README.md#where-everything-stands-beagle-crew).
Where the build differs from the mockups below, "As built" at the end says
how.

## Main screen

One list, in three parts: what is waiting on you, every open project's
lead, then the manager. `j`/`k` move through all of it; the pane at the
bottom shows the selected row.

```text
 beagle crew   manager ● alive   watcher ● 8s ago   STOP off         4 leads · 3 alive · 1 waiting
╭ Waiting on you ──────────────────────────────────────────────────────────────────────────────╮
│ ▶ crew-tui      01 Investigate: the sandbox and scout…   PR #199 is green: will you…   4m  ●  │
│   widgets-api   03 Add the retry budget                  no lead: R to start it        2h  ○  │
├ Leads ───────────────────────────────────────────────────────────────────────────────────────┤
│   crew-tui      ● alive    02 Sketch the crew TUI's screens…   working   1/11   1 sbx    1m   │
│   widgets-api   ○ none     03 Add the retry budget              blocked   2/6             2h   │
│   recap-v2      ● alive    05 Render the archive               waiting   4/9    2 sbx    9m   │
│   notes-sync    ◌ dead     02 Pick the sync format              working   1/4            31m   │
├ Manager ─────────────────────────────────────────────────────────────────────────────────────┤
│   manager       ● alive    crew · manager                                                    │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
╭ crew-tui · 01 Investigate: the sandbox and scout TUIs… ──────────────────────────────────────╮
│ blocked 4m ago: PR #199 (crew TUI research doc, docs only) is green: will you merge it?       │
│ 14:02  PR #199 CI green (gate, standards); ready for the user's merge                          │
│ 13:58  wrote crew/docs/research/tui.md (231 lines) + README index row; PR #199 opened        │
│ lead ● alive · opus · session 41e310e7 · window crew · crew-tui · 02 Sketch…                  │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
 enter open · t jump to window · R start/resume · s stop · F fresh · ! stop all · ? help · q quit
```

- **Header:** the manager's state, the watcher's last heartbeat (red when
  older than two intervals or its pid is gone), and the STOP latch. Right:
  counts.
- **Waiting on you:** every blocked task, oldest first, with its question.
  The dot is its lead's state. `t` jumps to that lead's window to answer it
  there; `Enter` opens the lead on that task.
- **Leads:** one row per open project: lead state, current task (number,
  title, status), tasks closed/total, live sandbox workers, age of the last
  log line. Closed projects are hidden (`/` finds them).
- **Manager:** one row; the same keys work on it (`t`, `R`, `s`, `F`).
- **Bottom pane:** the selected row's question (if blocked), its last log
  lines, and the lead's facts.

When STOP is latched the header turns into a red bar and stays until it is
cleared:

```text
 STOP latched 14:20 by you — nothing starts and the watcher idles.  u clears it.
```

Lead states: `●` alive, `◌` dead (exited without being asked; the watcher
will resume it), `○` stopped, retired or none.

## Lead detail

`Enter` on a lead or waiting row. Four tabs (`Tab`, `]`, `[`, or `1`–`4`);
`Esc` or `b` goes back.

```text
 crew-tui  ● alive   Overview │ Log │ Session │ Workers                      opus · effort high
╭ Lead ────────────────────────────────────────────────────────────────────────────────────────╮
│ session 41e310e7   started 13:12 (1h 2m)   restarts 0   window crew · crew-tui · 02 Sketch…   │
│ goal: Running `beagle crew` on a terminal opens a live screen showing the whole crew…         │
├ Tasks ───────────────────────────────────────────────────────────────────────────────────────┤
│   [ ] 01 Investigate: the sandbox and scout TUIs…           blocked   PR #199: will you merge…│
│ ▶ [ ] 02 Sketch the crew TUI's screens and keys…            working                           │
│   [ ] 03 Build the TUI's data model…                         todo                              │
│   …                                                                                            │
├ 02 · Next steps ─────────────────────────────────────────────────────────────────────────────┤
│ (the task's handoff, rendered as markdown)                                                     │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
 tab tabs · t jump to window · R resume · s stop · F fresh · o scout project · esc back · ? help
```

- **Overview:** the lead's record (session, model, effort, started,
  restarts, window), the project goal, every task with its status and block
  reason, and the selected task's `Next steps` (`j`/`k` choose the task).
- **Log:** the project's scout log, newest at the bottom, following new
  lines until you scroll up (`G` follows again).
- **Session:** the lead's pane as it is right now (a `rex capture` of its
  window, refreshed every 2 s while the tab is open). Nothing to show when
  the lead isn't alive; `t` jumps there to type.
- **Workers:** the lead's sandbox runs.

```text
 crew-tui  ● alive   Overview │ Log │ Session │ Workers
╭ Sandbox workers ─────────────────────────────────────────────────────────────────────────────╮
│   RUN                  TASK   STATUS        ATTEMPT   SPEND / BUDGET   PRS        STARTED      │
│ ▶ sbx-fix-retry-3f9a   03     running       2         $1.80 / $5       #201       13:40        │
│   sbx-docs-7c1e        02     done          1         $0.60 / $3       #200       12:05        │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
╭ sbx-fix-retry-3f9a ──────────────────────────────────────────────────────────────────────────╮
│ status running · attempt 2 · resumes 1 · no-progress 0                                         │
│ PRs: https://github.com/acme/widgets/pull/201 (draft)                                          │
│ checkpoint: (its `## Learned` / `## Blocked by`, as markdown)                                  │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
 v runner log · s stop run · Y copy PR url · i copy id · esc back · ? help
```

Light workers (a lead's subagents) aren't recorded anywhere yet, so they
aren't shown; see "Not in v1".

## Audit

The second top-level tab (`Tab` or `2` from the main screen). Every crew
action, newest first.

```text
 beagle crew   Crew │ Audit                                         since 24h · project: all
╭ Audit ───────────────────────────────────────────────────────────────────────────────────────╮
│   TIME    ACTOR              ACTION         RESULT    PROJECT       DETAIL                     │
│ ▶ 14:20   user               stop.all       ok        —             3 leads, 1 run stopped     │
│   14:02   lead crew-tui      brain.write    ok        crew-tui      personal: 1 note           │
│   13:12   user               lead.start     ok        crew-tui      session 41e310e7           │
│   13:10   manager            limit.refused  refused   widgets-api   --config is the user's     │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
 / filter · f since (1h · 24h · 7d · all) · p this project only · enter details · ? help
```

`Enter` shows the whole record (its `detail` as pretty JSON). `/` filters
on any text; `p` toggles "only the project under the cursor".

## Confirm

Every action that changes something opens this, as in `beagle sandbox`.
`y` or `Enter` runs it; `n`, `Esc` or `q` cancels; other keys do nothing.

```text
            ╭ STOP crew-tui ───────────────────────────────────────────────╮
            │ Asks the lead to write its handoff, then ends it              │
            │ (/exit, then SIGTERM) and closes its window. Its scout task   │
            │ stays as it is; R resumes it later.                           │
            │                                                               │
            │ y yes · n cancel                                              │
            ╰───────────────────────────────────────────────────────────────╯
```

`!` (stop everything) has a red border and says what it stops: every lead
(one shared handoff wait of up to 60 s), the manager, every crew-started
sandbox run, then latches STOP until `u`. An action that doesn't apply is
refused in the footer instead (for example `R` on a live lead: "alive: t
jumps to it").

## Help

`?` opens `beagle_tui::chrome::draw_help` with the key table below; any key
closes it.

## Keys

Standard keys (`docs/CODING_STANDARDS.md`, "Terminal UIs"), as every beagle
TUI:

| Key | Does |
|---|---|
| `j`/`k`, `↑`/`↓`, `g`/`G`, `ctrl-d`/`ctrl-u` | move; in Log, `G` also follows new lines |
| `Enter` | open: a lead's detail, a worker, an audit record |
| `Esc`, `b` | back |
| `Tab`, `]`, `[`, `1`–`9` | cycle or jump tabs (Crew/Audit; a lead's four tabs) |
| `?` | help |
| `q`, `Q`, `ctrl-c` | quit |
| `r` | refresh now |
| `/` | filter the Audit tab (from either tab) |
| `o` | show the project in scout (`beagle scout show` in a pager), as `beagle sandbox` does |
| `y`, `Y`, `i` | copy the line, the URL (a PR), the id (project, session or run) |
| `E` | not used: tasks are edited in scout, not here |
| `w` | not used: no side pane |

Crew's own keys:

| Key | Does | Asks first | Same as |
|---|---|---|---|
| `t` | jump to the lead's (or manager's) Rex window | no | `beagle crew lead <p>` on a live lead |
| `R` | start the lead, or resume a dead or stopped one | yes | `beagle crew start <p>` |
| `s` | stop the lead (handoff, then exit); on a worker, stop the run | yes | `beagle crew stop <p>`, `beagle sandbox stop <id>` |
| `F` | fresh: stop the lead and start a new session | yes | `beagle crew lead <p> --fresh` |
| `!` | stop everything and latch STOP | yes (red) | `beagle crew stop --all` |
| `u` | clear STOP | yes | `beagle crew unstop` |
| `v` | a worker's runner log in a pager | no | `beagle sandbox logs <id>` |
| `f`, `p` | audit: since window, this project only | no | `beagle crew audit --since …` |

No key writes to GitHub, so none of the reserved capitals (`A` `M` `P` `D`
`X`) is bound. Merging stays the user's step, in the browser or `gh`.

## Not in v1

- **Light workers.** Nothing records a lead's subagents; a later task could
  read them from the lead's transcript.
- **Permission prompts in a lead's pane.** Only scout blocks count as
  waiting. Spotting a Claude permission prompt needs `rex capture` plus
  matching its text, which is fragile; the Session tab shows it meanwhile.
- **Every sandbox run.** Only runs crew started (each lead's `workers`)
  show; `beagle sandbox` lists the rest.
- **Stop now.** `s` always stops gracefully; `beagle crew stop <p> --now`
  stays on the command line.

## As built

- **Header**: the counts read `N projects · A alive · W waiting`, and drop
  out on a terminal too narrow for them; a late watcher reads `● 8m ago,
  late` in red, a missing one `✗ not running`.
- **`Tab` on the list** switches Crew and Audit (`1`, `2`); in a lead's
  detail it cycles that detail's tabs (`1`–`4`). `esc` on Audit goes back
  to Crew. The manager row has no detail.
- **`/`** filters the Audit tab only; filtering the leads list wasn't
  built, and closed projects still don't show (they aren't in the status
  report).
- **Audit times** show to the minute (`12-14 20:41`); `enter` shows the
  record with its seconds. The tab reads the log on its own thread every
  5 s while open, rotated files too.
- **On the Audit tab** the action keys are refused (they'd act on a lead
  you can't see).

The open questions, answered:

1. **Session tab**: a live `rex capture` of the lead's pane, as proposed.
2. **`t` across Rex sessions**: crew focuses the window, then asks the Rex
   app to show it, which works only with Rex → Settings → General → Remote
   Control on; otherwise the footer says which session and window to
   switch to.
3. **Opening a sandbox run**: crew's own worker view plus `v` for the
   runner log, as proposed.
