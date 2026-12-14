# Research: live dry run

Scout task `beagle-crew` / 17. One pass through crew end to end on real
processes: the manager, two leads, a light worker, a sandboxed worker that
stops `agent_blocked` and is resumed, a task blocked for the user, a
project closed with a brain note, `stop --all` and the audit log. Run on
2026-12-14 against `main` at d474fcd (the release 0.35.0 build), Claude
Code 2.1.306 on the host and 2.1.341 in the sandbox image.

## Setup

Everything was throwaway and isolated from a real crew:

- A private repo `<owner>/crew-dry-run`: `greet.js`, `greet.test.js`
  (`node --test`) and a README. Two clones in temp folders, one per lead.
- A temp state folder (`BEAGLE_CREW_STATE`), Rex session label
  `crew-dry-run` (`BEAGLE_CREW_REX_SESSION`), a temp `crew.toml`
  (`BEAGLE_CREW_CONFIG`), a throwaway scout store (`BEAGLE_SCOUT_ROOT` plus
  a `.scout-store` marker above the clones), and a temp `XDG_STATE_HOME`
  for the event spool.
- Every role on `claude-haiku-5-5` (lead and manager effort `low`,
  `[roles.sandbox_worker]` effort `low`), `max_restarts_per_day = 2`.
- A brain: a bare git repo plus a clone, listed as `[[brains]] test`;
  project A may write it.
- `[runners.claude] path` pointed at a small wrapper script that put the
  source build first on `PATH`, exported the store, spool and config
  variables, and `exec`ed the real `claude` (so the pid and command line
  are claude's, as `stop`'s identity check wants).
- The watcher ran in the foreground (`beagle crew watch`) in a second Rex
  session, not as the launchd agent.
- Projects: `dryrun-alpha` (01: ask a light worker what `greet("Ada")`
  returns; 02: summarize the README) and `dryrun-beta` (01: add
  `farewell(name)` through a sandboxed worker whose plan has a `## Stop
  when` line that always triggers; 02: ask the user which Node version to
  declare).

## Summary

| # | Step | Expected | Actual | Result |
|---|---|---|---|---|
| 1 | `config check`; watcher in a pane | Config prints; watcher heartbeats | Both, at once | Pass |
| 2 | Start the manager; ask for status | Answers from `beagle crew --json` | First refused (folder untrusted); after trusting, started in 1.4 s, ran only `beagle crew --json`, answered in 3 s | Pass |
| 3 | Manager starts both leads; windows follow the task | `<project> · <NN task>` labels | Refused twice (trust, below), then both up in about 5 s; renamed about 13 s later when the leads ran `task start`, and back to `· idle` between tasks | Pass, rough edges fixed |
| 4 | Lead A uses a light worker | Subagent on `[roles.worker]`'s model | One subagent, all its turns on haiku; both tasks closed in 42 s. The lead passed `model: "haiku"` itself (see Model checks) | Pass |
| 5 | Lead B: sandboxed worker, `agent_blocked`, answer, resume, done | Draft PR; progress in lead B's task | `worker.run` → stop seen 26 s later → lead answered under `## Decisions` and ran `worker resume --plan` 9 s later → `done` 42 s after that, one draft PR, $0.01 | Pass |
| 6 | A task blocked for the user | Shows under "Waiting on you" with its window | Shown with the question and `go to: crew-dry-run · dryrun-beta · 02 node-version`; answered in the lead's pane (by the tester, as the user); closed in 9 s | Pass |
| 7 | Close project A: brain note, retire | Note pushed; lead retired | First close: retired in 31 s but the lead wrote **no note** (below). Reopened with an explicit task: note pushed through `brain write`, then a second note on close; retired 54 s after `status done` | Pass on the second try |
| 8 | `stop --all --yes`; start refused; `unstop` | Everything stops; crew's Rex session closes | 5.7 s; lead and manager exit 0; session closed; `start` and `manager` refused under STOP; watcher idled; `unstop` cleared it, lead stayed stopped | Pass |
| 9 | `beagle crew audit` | The whole story | 54 lines, every step above (only `lead.ready` is not audited, as designed) | Pass |

## Model checks

- **Light workers use `[roles.worker]`'s model unless the lead names
  another.** The lead's environment had `CLAUDE_CODE_SUBAGENT_MODEL` set
  from `[roles.worker]`, and its subagent ran on that model. But the lead
  also passed `model: "haiku"` to the Agent tool. A direct check
  (`claude -p` on haiku with the variable set to a different model) showed
  the precedence: with no `model` parameter the subagent runs the
  variable's model; with one, the parameter wins. That explains the
  task-07 transcript record on a different model. The lead prompt now
  tells leads not to pass `model`, so crew.toml decides.
- **The sandbox image's Claude Code accepts `--effort`.** The image pins
  2.1.341; `claude --help` lists `--effort <level>` (low, medium, high,
  xhigh, max), `--effort low` is accepted, and the run's log showed
  `claude: model claude-haiku-5-5, effort low`. An unknown value only
  warns and falls back to the default, so `plan check` remains the guard.

## Timings

| What | Time |
|---|---|
| `config check` | 0.2 s |
| `manager` (start to window) | 1.4 s |
| Manager status answer (haiku) | 3 s |
| Two leads started by the manager | about 5 s |
| Window rename after `task start` | about 1 s from the scout event |
| Lead A, two read-only tasks with one light worker | 42 s |
| Sandboxed worker: run → `agent_blocked` seen | 26 s |
| Lead answers and resumes | 9 s |
| Resume → `done` seen | 42 s |
| Close → retired (with a brain note) | 54 s |
| `stop --all --yes` | 5.7 s |

The watcher saw each worker stop within its 10-second poll of the run's
`state.json` and typed one `[crew] Worker sbx-… stopped: …` line into the
lead's pane; the sandbox's 26 log lines landed in lead B's task (`sbx-<id>:`
lines in its `log.md`), and no `sandbox-<id>` project was created.

## Rough edges

Fixed in the same PR (with tests):

1. **Trust above a git repo doesn't count.** With only a folder above the
   repo trusted, crew's check of `~/.claude.json` passed (it walked every
   ancestor), Claude Code showed the trust dialog anyway, and crew closed
   the window with a "not trusted" error. Claude Code ignores trust given
   above the repo, so `trusted_in` now stops at the folder's git root.
2. **A refused first start became a crash the watcher retried.** When the
   trust dialog showed, the record was left `dead`, and the watcher's
   recover tried it again on its next tick (each try opened and closed a
   window). The record is now `stopped`: only the user can trust a folder.
3. **The trust message said "start the lead again"** for the manager too;
   it now says to run the crew command again.
4. **`Write(<path>)` deny rules never match.** Claude Code 2.1.306 prints
   `Deny rule Write(…) never matches · use Edit(…)` at the top of every
   crew session, one per path rule. Checked live: `Edit(<path>)` already
   denies the Write tool there, so the `Write(<path>)` twins are gone (the
   manager's blanket `Write` deny stays).
5. **`beagle crew brain write --help` was an error**, and the general help
   pointed at `crew/docs/design.md`, which a lead in another repo can't
   read. It now prints the usage and the changes format.
6. **Leads could override the worker model** (see Model checks): prompt
   fixed.

Left as follow-ups (scout tasks added):

- **A lead's `beagle` is the one on the login `PATH`, not crew's.** The
  wrapper's `PATH` reached the lead process, but Claude Code's Bash tool
  rebuilds `PATH` from the user's shell snapshot, so the leads ran the
  Homebrew `beagle`. In this run that was the same commit; in general it
  means a lead can run an older crew than the one that started it. Crew
  could hand leads an absolute path (for example a `BEAGLE_BIN` variable
  named in the prompt and allow rules).
- **Leads can't read a brain they may write.** The lead prompt names the
  writable brains but never their paths, so a lead can't search them or
  learn the hub names; on the first close the lead skipped the note for
  that reason. Crew could give leads a read path or a `brain show`/`ls`.

Noted only:

- `node` was not on `PATH` in the leads' shells (a Node install that lives
  in a version manager's folder is set up only by the interactive shell
  config), so lead A couldn't run the tests itself. Environment, not crew.
- The sandbox image is tagged with the `beagle` version. A Homebrew
  upgrade between runs (it happened mid-run) makes the next `worker run`
  fail at once with `the image beagle-sandbox:<v> isn't built`. Crew
  handled it well: `worker.stop_seen failed`, the lead blocked the task
  with the exact command, and after `beagle sandbox image build` it ran a
  new worker. Rebuilding the image after an upgrade is the documented step.
- The sandbox wrote its run folders under `~/.local/state/beagle/sandbox`
  even with `XDG_STATE_HOME` pointed elsewhere; cleanup was by hand.
- The lead's plan put prose after the `` `node --test` `` code span in
  `## Done when`, so the runner did not run it as a check; the lead ran
  the test on the PR branch itself.
- Leads edit their own scout task files with the Edit tool (ticking steps,
  Outcome); that's allowed and worked.

## Cleanup

The draft PR was closed and its `sandbox/<id>/…` branches deleted (the repo
is kept for the next run); the watcher, test Rex sessions, run folders,
state folder, store and brain were removed and the podman machine stopped.
Claude Code's own entries for the temp folders (`~/.claude.json` trust,
transcripts) were left alone.
