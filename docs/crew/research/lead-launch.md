# Research: launching, resuming, watching and stopping a lead

Scout task `beagle-crew` / 02. Every recipe below was run at least once on
2026-12-11 with Claude Code 2.1.277 and 2.1.306 and Rex 1.0.1, using a cheap
model (`claude-haiku-5-5`) and a throwaway project folder. Paths are generic:
`<project-dir>` is the project's folder, `<role-file>` the lead's role prompt,
`<claude>` an absolute path to the `claude` binary.

## Summary

- **Start:** `rex window new` (or `rex new`) with `-c <project-dir>` and
  `claude --session-id <uuid> --name <n> --model <m> --effort <e>
  --append-system-prompt-file <f>` as the pane's program. The id, name, model,
  effort and role prompt all apply. The transcript lands at
  `~/.claude/projects/<slug>/<uuid>.jsonl`.
- **Resume:** `claude --resume <uuid> --model <m> --effort <e>`. History, the
  name and the role prompt come back on their own; **model and effort must be
  re-passed**. Passing `--name` again is harmless.
- **Alive:** the Rex block is the primary signal (`rex wait` returns within
  ~0.3 s of death, with the exit code). Fallback: the pid in
  `~/.claude/sessions/<pid>.json` (match on `sessionId`, then check the pid is
  running), which also says `idle` or `busy`.
- **Stop:** type `/exit` (exit 0) or send SIGTERM (exit 143); both are clean.
  Closing the pane is also clean (SIGHUP). `kill -9` loses the turn in flight,
  leaves a stale presence file and orphans the lead's running tool processes.
- **Send and capture:** `rex send` + `rex send-key enter` works while the lead
  is busy (the message is queued and delivered after the current turn);
  `rex capture --trim` reads the screen.
- **Scout:** `beagle scout task attach <project> <task> --session <uuid>`
  works from outside the session, even before the transcript exists.
- **Biggest surprise:** `--resume` of a session that is **still running** is
  not refused. It runs a twin turn that writes into the same transcript. Crew's
  lock must check liveness before every resume.

## Where the lead lives: one `crew` session, one window per lead

Recommended: one Rex session labelled `crew`, and one **window (tab)** per
lead, labelled with the scout project slug. The lead is that window's first
block.

Why a window rather than a session or a split pane:

- **A window is a lead's own space.** Matt (or the lead) can split a diff or
  log pane beside it without disturbing other leads, and `rex window close`
  closes the lead and anything opened beside it together.
- **No empty-session leaks.** When the last pane of a session closes, Rex keeps
  the session with zero windows (`exit_empty: false`). With a session per lead,
  crew would have to `rex kill` each one after every exit or crash. With one
  `crew` session, only windows come and go.
- **One place to look, one switch to kill.** All leads are tabs in one session;
  `rex kill <crew-session>` stops every lead at once (a natural backing for
  `beagle crew stop --all`).
- A split pane inside a shared window is the worst fit: leads would fight for
  space, and closing one would reflow the others.

Run claude **as the pane's program** (not typed into a shell). Then the block's
life is the lead's life: when claude exits for any reason the block closes, and
`rex wait` reports the exit code. (Rex keeps a pane open after a *quick* startup
failure so its error stays readable; crew should capture it and then close it.)

## Recipes

Set these first (crew fills them from `crew.toml` and its state):

```sh
claude_bin=<claude>            # absolute path, see Gotchas
project_dir=<project-dir>
role_file=<role-file>
lead_name=crew-lead-<project>
model=<model>                  # e.g. claude-haiku-5-5
effort=<effort>                # low|medium|high|xhigh|max
```

### Find or create the `crew` session

```sh
crew_session=$(rex ls --json | jq -er '.sessions[] | select(.label=="crew") | .session_id') ||
  crew_session=$(rex new crew --window home --json | jq -er '.session_id')
```

`rex new` always creates a first window; crew can keep it as a home tab or
close it after the first lead opens. Every later command passes
`-s "$crew_session"`: **block ids alone are not enough** when the block is in
another session (`rex capture -b <block>` fails with "block target not found"
unless `-s` names the session).

### Start

```sh
session_id=$(uuidgen | tr 'A-Z' 'a-z')
created=$(rex window new -s "$crew_session" "<project>" -c "$project_dir" --focus=false --json -- \
  "$claude_bin" --session-id "$session_id" --name "$lead_name" \
  --model "$model" --effort "$effort" --append-system-prompt-file "$role_file") || exit
window_id=$(printf '%s' "$created" | jq -er '.window_id')
block_id=$(printf '%s' "$created" | jq -er '.block_ids[0]')
# record session_id, window_id, block_id in crew state; attach to scout now (see Scout)
```

Verified:

- Banner shows the model and effort (`Haiku 5.5 with low effort`); the name is
  drawn on the prompt box's border.
- The transcript is `~/.claude/projects/<slug>/<session_id>.jsonl`, where
  `<slug>` is the **real path** of the folder with every `/` and `.` turned
  into `-` (on macOS a `/tmp/...` folder becomes `/private/tmp/...`, so the
  slug starts `-private-tmp-`). It holds `custom-title` and `agent-name`
  records with the name, and each assistant message records `model`; effort is
  recorded as `"effort":"low"`.
- A role file saying "start every reply with `LEAD:`" was obeyed.
- Readiness: wait until `~/.claude/sessions/<pid>.json` exists (pid from
  `pgrep -f "session-id $session_id"` or `rex block call ... process`), then
  the prompt box is ready for input.

### Resume (after a crash, a kill, or a closed pane)

First make sure it is really dead (see Alive check) — never resume a live lead.

```sh
created=$(rex window new -s "$crew_session" "<project>" -c "$project_dir" --focus=false --json -- \
  "$claude_bin" --resume "$session_id" --name "$lead_name" \
  --model "$model" --effort "$effort") || exit
block_id=$(printf '%s' "$created" | jq -er '.block_ids[0]')
```

Run in the **same folder** as the start: the transcript is found under the
folder's slug.

Verified, after `kill -9`, after closing the pane, after SIGTERM and after
`/exit`: the conversation was intact each time (the lead recalled codewords
given before each death).

If the lead died mid-turn, the screen shows the last prompt and
`Interrupted · What should Claude do instead?`. Claude does **not** carry on by
itself; crew should send a short "you were restarted, continue where you left
off" message after resuming.

### Which flags must be re-passed on resume

| Flag | Restored by `--resume` alone? | Re-pass? |
| --- | --- | --- |
| history | yes | — |
| `--name` | yes (name came back on the border) | optional, harmless |
| `--append-system-prompt-file` | yes: the system prompt is **snapshotted** on the first request (`--system-prompt-snapshot on`, the default) | no; a different file on resume is **ignored** (tested: a `WORKER:` file on resume, lead kept answering `LEAD:`) |
| `--model` | only if that CLI version knows the model; 2.1.277 did not know `claude-haiku-5-5`, fell back to Opus, and the session then *stayed* on Opus at the next bare resume | **yes, always** |
| `--effort` | no (came back as the default `high`) | **yes, always** |
| working directory | no | yes: `-c <project-dir>` |

Consequence: changing a lead's role prompt needs a new session (or a
compaction); changing its model or effort only needs a resume with new flags.

### Alive check

Three signals were measured. All noticed death within the first poll
(≤ 0.3 s after `kill -9`, SIGTERM, `/exit` or closing the pane).

| Signal | How | Notices death | Notes |
| --- | --- | --- | --- |
| **Rex block** (primary) | `rex wait -s "$crew_session" "$block_id" --json` (blocking), or poll `rex block call -s "$crew_session" -b "$block_id" process` | ~0.3 s, pushes, gives the exit code (`0` /exit, `143` SIGTERM, `137` kill -9) | `process` also returns `child.pid` and `cwd`. A missing block = dead or closed. |
| **Presence file** (fallback) | find `~/.claude/sessions/*.json` with `.sessionId == $session_id`, then `kill -0 $pid` | instant via the pid check | Has `status` (`idle`/`busy`), `name`, `cwd`, `messagingSocketPath`. **Stale after `kill -9`**: the file stays, so the pid check is required. Removed on clean exit. Probably what session discovery (`ListAgents`) reads. |
| Process by id | `pgrep -f "$session_id"` | instant | Matches argv, so it works for both `--session-id` and `--resume` launches. Cheap, but can't tell busy from idle. |

Recommendation: **primary = the Rex block** (crew owns the block id and
`rex wait` gives a push with the exit code); **fallback = the presence file
plus `kill -0`** (works without Rex state, e.g. after crew's state is lost or
the block id is stale, and tells idle from busy). Use `pgrep -f <uuid>` as the
last-ditch "is any process using this session" check before a resume.

Waiting for a lead to finish a turn (useful for send-and-capture):

```sh
pid=$(rex block call -s "$crew_session" -b "$block_id" process | jq -er '.child.pid')
until [ "$(jq -r .status ~/.claude/sessions/$pid.json)" = idle ]; do sleep 1; done
```

### Stop

Clean (preferred):

```sh
rex send-key -s "$crew_session" -b "$block_id" ctrl+u   # clear any typed or suggested input
rex send -s "$crew_session" -b "$block_id" '/exit'
rex send-key -s "$crew_session" -b "$block_id" enter
rex wait -s "$crew_session" "$block_id" --for 15s --json   # {"exit_code":0}
```

If `/exit` doesn't land within the timeout (e.g. a dialog is open), escalate:

```sh
kill -TERM "$pid"                                   # exit 143, still clean
rex window close -s "$crew_session" "$window_id"    # closes the tab; claude gets SIGHUP
```

What each loses:

| Method | Exit | Turn in flight | Presence file | Cost record | Child tool processes |
| --- | --- | --- | --- | --- | --- |
| `/exit` | 0 | n/a (idle) | removed | written | n/a |
| SIGTERM | 143 | interrupted | removed | written | not checked |
| close pane (SIGHUP) | — | interrupted | removed | written | not checked |
| `kill -9` | 137 | lost; shows `Interrupted` on resume | **stale** | not written | **orphaned** (a running `python3 ... sleep` kept running after the lead died) |

In every case the transcript up to the last completed message survives, so
`--resume` works after all four.

### Send and capture

```sh
rex send -s "$crew_session" -b "$block_id" 'message text'
rex send-key -s "$crew_session" -b "$block_id" enter
rex capture -s "$crew_session" -b "$block_id" --trim | tail -n 40
```

- **While busy:** the message is queued (screen shows `Press up to edit queued
  messages`) and delivered right after the current turn; the lead answered both
  in one reply. So `rex send` is a usable fallback for messaging, but it
  arrives as Matt's own typing, which matters for authority (see consequences).
- **Capture is the screen, not the transcript.** It includes the prompt box,
  status line and, sometimes, a greyed-out **suggested next prompt** in the
  input line (`❯ what's the codeword again?` appeared without anyone typing
  it). Read replies from the transcript JSONL when you need them exactly; use
  capture to see dialogs and state.
- Clear the input with `ctrl+u` before sending a command such as `/exit`.

### Scout

```sh
beagle scout task attach <project> <task> --session "$session_id"
beagle scout session show <project> <task>
```

- Attaching from outside the session works; the id is appended to the task's
  `sessions = [...]` front matter and scout mirrors the transcript into the
  project's `sessions/` folder.
- Attaching an id **before** the lead's first prompt works too: scout shows
  nothing for it until the transcript appears, then picks it up. So crew can
  attach right after start.
- `beagle scout task attach --help` is not supported (prints the global usage
  with "unknown flag"); the usage line is
  `task attach <project> <task> [--session <id>]`, default
  `$CLAUDE_CODE_SESSION_ID`.

## Gotchas

1. **`--resume` of a live session is not refused.** A second
   `claude -p --resume <uuid>` ran a turn while the lead was open in its pane;
   both turns went into the same transcript, and the pane never showed the
   twin's turn. Crew must check liveness (block, presence file, `pgrep`) and
   hold its lock before every resume.
2. **`--session-id` refuses any id whose transcript exists**, live or dead
   (`Error: Session ID … is already in use.`). Start uses `--session-id` once;
   everything after is `--resume`. This blocks a twin *start*, not a twin
   resume.
3. **Which `claude` runs depends on PATH.** Rex runs the command through the
   login shell's environment without interactive startup files, so the pane
   picked a different, older `claude` (2.1.277) than an interactive shell
   (2.1.306). The old one didn't know the test model. Crew should store an
   absolute `claude` path in `crew.toml` (or resolve it once) and pass it.
4. **Unknown model names degrade quietly.** A CLI that doesn't know the model
   warns once on start; on resume it falls back to Opus and records that as the
   session's model. Crew should check the model name against the CLI it runs,
   and always pass `--model` on resume.
5. **Workspace trust dialog.** The first launch in a never-trusted folder stops
   at "Is this a project you created or one you trust?" before anything runs.
   Acceptance is stored in `~/.claude.json` under
   `projects["<real path>"].hasTrustDialogAccepted`. Crew should check that
   flag before starting and, if false, tell Matt rather than accepting for him
   (sending `down` + `enter` does accept it).
6. **Rex targeting.** Commands default to the caller's session; pass
   `-s <crew-session>` with every block command. `rex ls --json` returns
   `{"sessions":[...]}`.
7. **Empty sessions linger** after their last pane closes (see the layout
   section).
8. **`kill -9` orphans tool processes** the lead was running, and leaves a
   stale `~/.claude/sessions/<pid>.json`.

## Consequences for `beagle crew start / lead / stop`

- **State per lead:** project slug, `session_id`, `crew_session`, `window_id`,
  `block_id`, `pid`, `claude_bin`, model, effort, role-file hash, started-at.
- **`start <project>`:** take the project lock; if a lead is recorded and alive
  (block alive, or presence + `kill -0`, or `pgrep -f <uuid>`), focus it and
  stop. If recorded but dead, resume. If none, check folder trust, pick a new
  uuid, launch with `--session-id`, wait for the presence file, attach the id
  to scout, send the opening brief.
- **Resume path:** relaunch in the same folder with `--resume` plus `--model`,
  `--effort` (and `--name`), then send a "you were restarted" nudge. If
  crew.toml's model or effort changed, the resume applies them. If the role
  prompt changed, it will **not** apply to an existing session; crew should
  warn, or start a fresh session that is briefed from scout.
- **Watcher:** one `rex wait` per lead (or a `rex events` stream on the crew
  session) tells crew within a second that a lead died, with its exit code
  (137 means killed, 143 terminated, 0 clean). That is the trigger for
  auto-resume and its caps.
- **`stop <project>`:** `/exit` via `rex send`, wait up to ~15 s, then SIGTERM,
  then close the window. Never `kill -9` first. Release the lock and remove
  stale presence files only after confirming the pid is gone.
- **`stop --all`:** stop each lead cleanly, then `rex kill <crew-session>` as
  the last resort.
- **Messaging:** `rex send` works even when the lead is busy, but text typed
  into the pane is indistinguishable from Matt typing. Use it only as a
  fallback and have the role prompt say crew-delivered messages carry a fixed
  prefix; prefer the session messaging researched in task 01.

## Open questions

- **`claude --bg` / `claude agents` / `claude attach`.** Claude Code has its own
  background sessions with a stop/attach lifecycle. They might replace the Rex
  pane, or complement it (headless leads Matt attaches to on demand). Not
  tested here.
- **What `ListAgents` reads.** The presence file has `peerProtocol`,
  `peerFeatures` and `messagingSocketPath`, so it is likely the source for
  session discovery; task 01 should confirm and say whether a stale file (after
  `kill -9`) shows up as a ghost.
- **Orphan cleanup after `kill -9`.** Should crew kill the dead lead's process
  group? Rex's block may know it; not tested.
- **Compaction and the role snapshot.** The snapshot is re-rendered only after
  compaction; a long-lived lead's role text may change at that point if the
  file changed. Decide whether crew pins role files per session.
- **Mac restart.** Rex restores sessions, but does it re-run the pane's
  command? If it does, it would rerun `--session-id` and fail with "already in
  use"; if it doesn't, crew's watcher must resume. Belongs in failure drills
  (task 15).
