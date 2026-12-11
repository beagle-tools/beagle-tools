# Research: failure drills

Scout task `beagle-crew` / 15. Each drill broke something on purpose with
real processes and checked that crew ended in the safe state from
[`design.md`](../design.md) ("Failure modes and recovery"). Run on
2026-12-11 with Claude Code 2.1.30x, a cheap model (`claude-haiku-5-5`),
leads in a separate Rex session (`BEAGLE_CREW_REX_SESSION`), a temporary
state folder (`BEAGLE_CREW_STATE`), a throwaway scout store
(`BEAGLE_SCOUT_ROOT`, plus its `.scout-store` marker so the leads used it
too), and a temporary crew.toml (`--config`) with `max_restarts_per_day = 2`.
Each lead had a slow scout task (count to 200 with `sleep 1`, or
`sleep 600`) so it was mid-task when broken. Everything was removed
afterwards.

## Summary

| # | Drill | Expected | Actual | Result |
|---|---|---|---|---|
| 1 | `kill -9` a lead's claude mid-task | Resumed once per crash, same session id, cap respected, no twin | Resumed within 10 s each time; one process and one window; the third kill hit the cap and the lead stayed `dead` | Pass |
| 2 | `beagle crew start P` twice at the same moment | One lead | One process started it, the other waited on the lock and focused it | Pass |
| 3 | Lead exits by `/exit` | `stopped`, not resumed | Before the fix: **resumed** by the watcher. After: `stopped` in `beagle crew` at once, marked stopped by the watcher, never resumed | Fixed |
| 4 | Restart simulation (watcher stopped, every lead killed with its Rex session, watcher started) | Open projects' leads resumed under the cap; closed ones not | Two resumed; one at its cap left `dead`; the `done` project's lead retired without a resume; the Rex session was recreated | Pass (needs the drill 3 fix) |
| 5 | Two leads writing the brain at once | Both land, no conflict | Both landed every run (one crew state: the lock serialized them; two crew states: one push was turned down and landed on its second try), hub linked each note once, two `brain.write` audit lines | Pass |
| 6 | Invalid crew.toml while leads run | Commands refuse; leads untouched; watcher logs and keeps running | As expected, for a TOML syntax error and for a bad value | Pass |
| 7 | Manager closed while leads work | Leads keep working; `beagle crew manager` resumes it | Leads untouched and status right, but a manager closed **before its first message** could not be resumed (`claude exited at once`). After the fix it starts a new session; one that was spoken to resumes | Fixed |
| 8 | STOP set while the watcher wants to auto-resume | Nothing starts | Watcher idled, `start`/`lead` refused, sweep reported only; after `unstop` the crashed lead resumed under the cap | Pass |
| - | Podman VM down when a worker starts | `worker run` reports to the lead, no retry loop | Not run: sandbox parts of crew are paused | Pending: task 13 |

Follow-ups: task 21 (`stop --all` leaves
the emptied crew Rex session open; the watcher does not audit
`config.invalid`).

## What the drills taught about the signals

Three facts, all checked live, shape how crew tells a crash from a
deliberate exit:

1. **Rex closes the pane when its program ends**, so by the time the
   watcher looks, the block is gone and `rex wait` has no exit code. Every
   crash in these drills was recorded as `exit_code: null`. The design's
   "exit 137 from `rex wait`" is not something crew can rely on.
2. **Claude removes its presence file on `/exit`, SIGTERM and SIGHUP**,
   and leaves it on `kill -9`. So "presence file gone" means "shut down
   gracefully", not "the user meant it". A Mac restart (SIGTERM at logout)
   and Rex going away (SIGHUP) look exactly like `/exit` on this signal.
3. **A typed `/exit` lands in `~/.claude/history.jsonl`** as
   `{"display":"/exit", "sessionId": …, "timestamp": …}`; a signal leaves
   nothing there.

So a lead "left on purpose" when its exit code is known and 0, or when its
presence file is gone **and** the last prompt typed into its session since
its launch is `/exit` or `/quit`. The manager keeps the presence-only rule:
crew never resumes it, so a graceful close is shown as `stopped`.

## Drills

### 1. `kill -9` a lead mid-task

`kill -9` of `lead-drill-a`'s claude while its Bash loop ran.

- The watcher's 10-second check found it dead (block gone, presence file
  left with a dead pid) and resumed it: `claude --resume <same id>` in a new
  window, restart nudge typed, one restart recorded (`by: watcher`,
  `exit_code: null`). `pgrep -f <session id>` showed one process; the Rex
  session had one window.
- Killed again: resumed again (two restarts).
- Killed a third time: `not resumed: 2 automatic restart(s) in 24 h, the
  cap`, record `dead`, `beagle crew` showed `dead`, audited
  `limit.refused`. The stale presence file stayed until the next resume or
  sweep removed it.
- The task's own background loop died with the lead (it stopped at 53 of
  200); the resumed lead read the log and carried on, as the restart nudge
  asks.

### 2. Two `beagle crew start` at once

Two `beagle crew start drill-c` launched in the same instant. One printed
`lead started`; the other blocked on `leads.lock`/`drill-c.lock`, then saw
the live lead and printed `lead is alive … focusing it`. One process, one
window, one presence file named `lead-drill-c`.

### 3. A lead closed with `/exit`

Escape, `/exit`, Enter typed into `lead-drill-b`'s pane.

- **Before the fix:** the pane closed, the exit code was lost, and the
  watcher's `recover` (which only trusted `exit == 0`) treated it as a
  crash and resumed it 5 seconds later.
- **Fix:** `Crew::left_on_purpose` (lead/upkeep.rs) applies the rule above;
  `recover` marks such a lead `stopped` and audits `lead.stop` with
  `by_itself: true, how: "/exit typed in its pane"`, and the status report
  uses the same check, so it shows `stopped` before the watcher gets there.
  New port `Host::last_prompt` reads the tail (1 MiB) of
  `history.jsonl`. An `/exit` typed before the lead's latest launch does not
  count.
- **After the fix:** `beagle crew` showed `stopped` within 3 s; the watcher
  logged `lead exited by itself (/exit typed in its pane); marked stopped,
  not resumed`; no process.
- Tests: `tests/drills.rs` (typed `/exit` with a lost code is a stop;
  SIGTERM and `kill -9` are crashes; an old `/exit` doesn't count; another
  session's `/exit` doesn't count; history parsing) and
  `tests/status.rs` (`stopped` before the watcher sees it).

### 4. Restart simulation

Four leads running (`drill-a` already at its cap, `drill-b`, `drill-c`
with one restart, `drill-d` new), plus the manager. Then: the watcher
stopped (SIGTERM), `drill-b`'s project set to `done`, and `rex kill` on the
test Rex session, which ended every pane (SIGHUP, as when Rex or the Mac
goes down). No presence file was left. Then the watcher was started again.

- First round: `drill-b` retired without a write-up (`project closed and
  the lead is not running`); `drill-c` and `drill-d` resumed; `drill-a`
  left `dead` at its cap; the manager left alone (crew never resumes it by
  itself). Crew recreated the Rex session for the resumed leads.
- This only works because of drill 3's history check: with the presence
  file alone, every lead would have looked like a clean exit and none would
  have come back.
- Not covered: a real reboot (not done on purpose), and the watcher being
  started by launchd at login.

### 5. Two leads writing the brain at once

Run in task 20, against a throwaway brain repo in a scratch folder: a
bare `origin` seeded with a brain folder `notes/` (`Home`, a `Tools` hub),
a temp crew.toml whose two projects `alpha` and `beta` may both write it,
temp crew state and a temp scout store. Two processes with
`BEAGLE_CREW_ROLE=lead` (one per project) waited on a start file, then ran
`beagle crew brain write --brain drill <project>.json` at the same moment.
Each request added one note with a link in `Tools`. The real gitleaks scan
ran on both.

- **One crew state (two leads on one Mac, one clone):** both exited 0 in
  under 2 s with `written and pushed (1 push)`; the second waited on
  `brain/<repo>.lock`. `origin/main`: seed + `drill: add Drill alpha`
  (`crew-lead: alpha`) + `drill: add Drill beta` (`crew-lead: beta`). The
  hub had one `updated:` (bumped to the day), each link once, no conflict
  markers. Audit: two `brain.write ok` lines, `lead:alpha` and
  `lead:beta`, with commit and attempt count and no note text. Outbox
  empty, clone clean.
- **Two crew states (like two machines, two clones), three runs:** every
  run, one push was rejected because the other landed first; that writer
  fetched, reset, re-applied the note and the hub link on top, and landed
  on its second push (`attempts: 2`). Same result otherwise: both notes,
  each linked once, one `updated:`, two `brain.write` lines.
- **Outbox:** with `origin` moved away, a write said `NOT written yet …
  queued in crew's brain outbox` (exit 0, `brain.outbox queued`). With it
  back, `beagle crew sweep` landed it (`brain.write ok`, actor `sweep`,
  `from_outbox` set) and emptied the outbox. The watcher runs the same
  retry after every sweep.
- **Refusals:** a `password: …` line was refused by crew's gitleaks rule
  (`brain.refused`, reason `secret`, rule id only), with nothing written;
  the same command from a plain terminal was refused (`only a lead writes
  brains`).

### 6. Invalid crew.toml while leads run

With two leads running, crew.toml was broken twice: a duplicate `[limits]`
table (TOML error), then `effort = "turbo"` (valid TOML, bad value).

- `start`, `lead`, `stop`, `sweep`, `manager` and `config check` printed
  the problem and `crew won't act until crew.toml is fixed`, exit 1, and
  audited `config.invalid`. `beagle crew` (status, read-only) still printed
  the table with a warning naming the problem. `stop --all` was not run: it
  works with a broken file on purpose.
- The watcher, at its next minute's re-read, logged each problem once and
  `doing nothing until crew.toml is fixed`, stayed up, and logged `crew.toml
  is valid again: acting again` after the fix.
- Both leads were untouched (same pids throughout).
- Gap: a lead that crashes while the file is broken is only resumed after
  the fix (the watcher is idle), which is the intended "no new actions".
  The watcher does not audit `config.invalid` (task 21).

### 7. The manager closed while leads work

- **First run:** `beagle crew manager`, then its Rex window closed before
  anyone typed in it. Leads kept working; `beagle crew` showed
  `manager: stopped`. `beagle crew manager` then failed: `claude exited at
  once`. Claude writes the transcript at the first message, so a session
  closed before then has nothing to `--resume` (`No conversation found`).
  Leads have the same gap if killed in the second between coming up and
  the brief being typed; each watcher retry would fail and count toward
  the cap.
- **Fix:** new port `Host::transcript_exists`
  (`~/.claude/projects/*/<id>.jsonl`). With no transcript, `beagle crew
  manager` starts a new session, and a lead's resume (by hand or by the
  watcher) starts a new one with `lead.fresh` audited (`why: no
  transcript`). Both keep the old id in `previous_sessions` and close the
  old window; a lead keeps its restart count, so the cap still holds.
  Tests in `tests/drills.rs`.
- **After the fix:** the manager came back as a new session; then, after a
  message was typed, its window closed again while two leads worked.
  Leads untouched, `manager: stopped`, and `beagle crew manager` resumed
  the same session id. One process.

### 8. STOP while the watcher wants to auto-resume

- With the watcher paused (SIGSTOP), `lead-drill-c` was `kill -9`ed and
  `beagle crew stop --all --yes` run. STOP was set first; the live leads
  and the manager were asked for a handoff and stopped; the crashed lead
  was marked `stopped`. After the watcher continued: nothing started, and
  `start`/`lead` refused with exit 1 naming STOP.
- Then the gap before `stop --all` marks leads: after `unstop` and a hand
  resume, `drill-c` was `kill -9`ed with the watcher paused, and the STOP
  file written. The watcher logged `STOP is set: doing nothing until it is
  removed` and started nothing; `beagle crew` showed `dead`; `sweep` was
  report-only.
- After `beagle crew unstop`, the watcher resumed the crashed `drill-c`
  under its cap (a crash, not a stop). Leads that `stop --all` marked
  `stopped` stayed stopped.

### Podman VM down when a worker starts

Not run: the sandbox parts of crew (tasks 11 to 13) are paused, and
`worker run` does not exist yet. Task 13 runs it.
