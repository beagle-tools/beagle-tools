# Research: where agents' working copies come from

Scout task `crew-work-dirs` / 01. Checked on 2026-12-14 with Claude Code
2.1.306 against beagle-tools at `102bfff`. Paths are generic: `<repos>` is
the folder where the user keeps real repos (`~/code/<owner>/`), `<repo>` one
of them, `<state>` crew's state dir (`~/.local/state/beagle/crew/`), and
`<work_root>` the folder crew will keep working copies in
(`~/.local/share/beagle/crew-work/` by default, see below).

## Summary

- **Nothing tells an agent where a working copy belongs.** Crew's role
  prompts (`crew/tui/prompts/`), the `/crew` and `sandbox-plan` skills, the
  scout and scout-build skills and `docs/SDLC.md` never mention clones or
  worktrees. So each agent improvises, usually `<repos>/<something>` next to
  `<repo>`.
- **Crew itself makes only brain clones**, under `<state>/brain/clone/`. A lead's
  folder (`[projects.<slug>] dir`) must already exist; crew canonicalizes it
  and never creates, clones or removes it.
- **The work root cannot live under `<state>`.** Crew's tool rules deny
  `Edit(/<state>/**)` to every session (`crew/tui/src/rules.rs`,
  `tool_rules`), and in Claude Code a deny wins over any allow. A lead whose
  folder is `<state>/work/<project>` cannot use Edit or Write on its own
  files. Found by doing it: a lead started in `<state>/work/<project>` had
  its first Write refused. So the work root goes in
  `~/.local/share/beagle/crew-work/`: a user data folder next to crew's
  state, not inside it.
- **Claude Code already has a place for worktrees:** `<repo>/.claude/worktrees/<name>`
  (the `EnterWorktree` tool, `claude --worktree`, and subagents run with
  `isolation: "worktree"`). beagle-tools already ignores it in `.gitignore`,
  and `scripts/check-standards.mjs` skips `.claude/` when it walks the tree.
- **Trust:** a worktree's trust follows its main checkout, wherever the
  worktree sits. A fresh clone needs one "trust this folder" click. Trust
  given to a folder above a repo does not carry into the repo.
- **Nobody cleans up after a lead.** Retire and sweep handle records, panes
  and presence files only; no code removes a lead's worktrees or clone.

## Every source of a working copy

| Source | What it makes | Where today | Cleaned up by |
|---|---|---|---|
| `beagle crew` brain clone (`crew/tui/src/brain/git.rs`, `Clone::open`) | `git clone --no-checkout` of a brain's remote | `<state>/brain/clone/<repo>-<hash>/` | never needed (crew reuses it; a broken one is removed and re-cloned) |
| `beagle crew start` / `lead` (`crew/tui/src/lead/launch.rs`) | nothing; uses `[projects.<slug>] dir` or `--dir` as given | wherever the user pointed it, made by hand | nothing |
| A lead or a light worker, improvising | `git worktree add ../wt-<x>` or a fresh `git clone` | next to the main checkout in `<repos>` | nothing (the user finds them later) |
| Claude Code `EnterWorktree` / `claude --worktree` / `isolation: "worktree"` subagents | a worktree on a new branch from `origin/<default>` | `<repo>/.claude/worktrees/<name>` | Claude Code asks to keep or remove on exit; subagent worktrees with no changes are removed |
| `beagle sandbox run` (`sandbox/tui/src/run/engine.rs`) | `git clone --branch <base>` | inside the container, `/work` (a volume) | the container and its volume; never on the host |
| `beagle agent` jobs with `isolation: worktree` (`agent/daemon/src/spawner.rs`) | `git worktree add --detach` | `~/.local/state/agentd/worktrees/<run id>` | `monitor.rs` removes it after the run (never forced; a dirty one is kept and noted) |
| `beagle agent` baseline `worktree-vacuum` (`agent/examples/baseline/`) | nothing; removes worktrees whose PR is merged or closed | scans checkouts up to 3 levels under `BASELINE_REPOS` (default `~/GitHub`) | itself |

What was actually next to a real repo on the user's machine (one main
checkout plus six extra folders):

| Folder kind | How to tell | Count |
|---|---|---|
| Linked worktree of the main checkout (other sessions' `wt-*`, an old detached one) | `.git` is a *file* (`gitdir: <main>/.git/worktrees/<name>`); listed by `git -C <main> worktree list` | 4 |
| Full clone made for a crew lead | `.git` is a *directory* with the same `origin` | 2 |

The crew.toml comment on one of those leads says "its own worktree", but it
is a full clone. Also, the main checkout's own `.claude/worktrees/` held only
logs and screenshots from earlier sessions, not worktrees.

## What each working copy needs

**Trust (Claude Code's folder dialog).** Claude Code keeps trust per folder
in `~/.claude.json` (`projects["<abs path>"].hasTrustDialogAccepted`). Rules,
as encoded and tested in `crew/tui/src/system/host.rs` (`folder_trusted_in`,
`main_worktree`) and `crew/tui/src/tests/names.rs`:

- A folder is trusted when it, or a folder above it, is trusted, but the walk
  stops at the git repo the folder is in. Trusting `<repos>` does not trust
  `<repos>/<repo>` (checked live with 2.1.306).
- A linked worktree is trusted when its main checkout is: its `.git` file
  names the git dir, and that git dir's `commondir` is the main `.git`.
  Claude Code makes no entry of its own for the worktree.
- A fresh clone has no entry, so it needs one click. Crew never clicks it:
  `beagle crew start` opens the dialog in the user's terminal
  (`lead/trust.rs`).

Checked on a throwaway layout (a clone `proj` plus two worktrees). Both a
nested worktree (`proj/.claude/worktrees/01-task`) and a sibling one
(`proj-wt/01-task`) resolve to `proj/.git`, so crew's check treats both as
trusted once `proj` is. Claude Code's own dialog was not run live on these
paths; the work root's live check should do that.

`~/.claude.json` also holds stale entries for folders that are gone
(throwaway crew test folders under `<repos>`). They do no harm but pile up.

**Tool rules.** Every crew session gets `Edit(/<state>/**)` denied, plus the
crew.toml path and Claude Code's settings files. Since a deny cannot be
narrowed by an allow, `<work_root>` must sit outside `<state>` (`~/.local/share/beagle/crew-work/`), or the blanket state deny must become a
list of protected paths inside `<state>`. The first keeps "a new state file
is protected by default"; the second loses it.

**Git identity.** beagle-tools needs commits from the GitHub noreply address
(`scripts/check-commit-email.sh`). A clone inherits the user's global
`user.email`. Crew's brain clones set `beagle-crew@localhost` only when git
has no identity at all. A worktree shares its main checkout's config.

**Remote and branches.** A clone gets `origin` from the URL it was cloned
from. Worktrees share the main checkout's remotes and branch namespace: one
branch can be checked out in only one worktree, so task branches need
distinct names (for example `<project>/<NN-task>`). Claude Code's own
worktrees branch from `origin/<default>` (`worktree.baseRef = fresh`).

**Ignore rules.** A worktree nested in the main checkout shows up as
untracked unless its folder is ignored. beagle-tools ignores
`.claude/worktrees/`. For a repo that does not, crew can add the line to the
clone's `.git/info/exclude` without touching the repo. A folder named
anything else (say `.worktrees/`) would also be walked by tree-walking checks
such as `check-standards.mjs`, which skips only `.git`, `.claude`, `target`,
`node_modules`, `dist`, `.astro`, `gen` and `build`.

**Instructions.** Claude Code reads `CLAUDE.md` from the working directory
and every folder above it. A worktree nested in the main checkout therefore
also loads the main checkout's `CLAUDE.md` (from whatever branch the main
checkout is on). For beagle-tools both point at the same `AGENTS.md`. The
design should note this rather than work around it.

**Disk.** Each Rust worktree builds its own `target/`. That is fine for a
few task worktrees, but it is a reason to remove them when a task closes.

## Finding and removing leftovers

- `git -C <main> worktree list [--porcelain]` lists every linked worktree
  with its HEAD and branch. A folder whose `.git` is a file is a worktree.
- `git -C <main> worktree prune` drops records of worktrees whose folders
  are gone. `git worktree remove <path>` refuses a dirty worktree unless
  `--force` is given, so it is the safe removal.
- Losing nothing on removal means no uncommitted or untracked changes
  (`git -C <wt> status --porcelain` is empty) and no unpushed commits
  (`git -C <wt> log @{u}..` is empty, or the branch is merged). Agent's
  `worktree-vacuum.sh` adds one more rule (the worktree's commit is its PR's
  head) and is the model to follow.
- A clone made for a lead is a whole repo: the same checks apply to every
  branch (`git for-each-ref` against `origin`) before it can go.
- `worktree-vacuum` only scans `BASELINE_REPOS` (default `~/GitHub`), so it
  will not see `<work_root>` unless that is added to the list.

## What the design has to decide

1. **Work root location:** outside `<state>` because of the tool rules (see
   above): `~/.local/share/beagle/crew-work/`. Crew should refuse a work
   root inside `<state>` in `config check`, so the mistake can't come back.
2. **Worktree folder:** Claude Code's `<clone>/.claude/worktrees/<NN-task>`
   (already ignored, skipped by checks, and where `EnterWorktree` and
   subagent isolation put them anyway) versus a sibling
   `<work_root>/<project>/worktrees/` with the clone one level down. Both
   inherit trust.
3. **Clone on start:** `[projects.<slug>] repo = "<owner>/<repo>"` with `dir`
   defaulting to `<work_root>/<slug>`; clone when missing, then the one trust
   click.
4. **Cleanup on retire:** remove only worktrees and clones that would lose
   nothing; report the rest instead of forcing.
5. **Leftovers outside the work root:** report them (`git worktree list` of
   each project's upstream checkout), never move or delete another session's.
6. **The rule in prompts and skills:** the lead's own folder is the only
   place for its working copies; the scout skills need the same line, since
   they are where leads read their workflow.

## Live check

Scout task `crew-work-dirs` / 06. Run on 2026-12-14 against `main` at
`9d76556`, Claude Code 2.1.306, every role on `claude-haiku-5-5`.

**Setup.** All of it was throwaway and kept apart from the user's own crew:

- A temp `crew.toml` (`BEAGLE_CREW_CONFIG`) with `work_root` in a temp
  folder (not under `<repos>` and not under `<state>`) and one project,
  `dryrun-wd`, with only `repo = "<owner>/crew-dry-run"` (a small private
  test repo).
- A temp state folder (`BEAGLE_CREW_STATE`), a throwaway scout store
  (`BEAGLE_SCOUT_ROOT`), a temp `XDG_STATE_HOME`, and Rex session
  `crew-test-06` (`BEAGLE_CREW_REX_SESSION`).
- `[runners.claude] path` pointed at a wrapper script that exported those
  variables and `exec`ed the real `claude`.
- The scout project had one task: in a worktree, add `NOTE.md`, push the
  branch and open a draft PR, without merging it.

| # | Step | Expected | Actual | Result |
|---|---|---|---|---|
| 1 | `beagle crew config check` | Shows the resolved folder | `work_root` resolved, plus `# dryrun-wd: <work_root>/dryrun-wd (clone of <owner>/crew-dry-run; beagle crew start dryrun-wd clones it)` | Pass |
| 2 | `beagle crew start dryrun-wd` from a terminal (a Rex pane) | Clone, then the trust prompt in place | Cloned to `<work_root>/dryrun-wd` (`project.clone ok`), `.claude/worktrees/` added to `.git/info/exclude`, then Claude Code's trust prompt in that terminal. Ctrl-C cancelled it cleanly (`cancelled; … stays untrusted. beagle crew start dryrun-wd asks again`, `lead.start error` audited) | Pass |
| 3 | The user trusts the clone once (`cd <clone> && claude`, Yes, `/exit`); `start` again | Lead starts in the clone, no prompt | Started at once in `<work_root>/dryrun-wd` | Pass |
| 4 | The lead does the task | Worktree at `<clone>/.claude/worktrees/01-add-note`, branch `dryrun-wd/01-add-note`, nowhere else | Exactly that (`git worktree list` and a search of the temp folder showed no other copy); pushed, draft PR opened 20 s after start. The clone's `git status` stayed clean | Pass |
| 5 | A dirty worktree (made by hand: `.claude/worktrees/00-dirty` on `dryrun-wd/00-dirty`, one untracked file) | Kept and reported | See 7 and 8 | Pass |
| 6 | PR closed unmerged (branch left on origin); project `done`; `beagle crew sweep` | Lead retires; pushed worktree removed; dirty one kept; clone kept | Retired in 7 s. Report: `kept worktree …/00-dirty (dryrun-wd/00-dirty): it has uncommitted or untracked changes (1 file)`, `removed worktree …/01-add-note (dryrun-wd/01-add-note): clean, nothing unpushed`, `kept its clone …: it still has 1 worktree(s)` | Pass |
| 7 | `sweep` again | Dirty worktree reported again | `kept` with the same lines | Pass |
| 8 | Remove the untracked file; `sweep` | Worktree and clone removed | `removed worktree …/00-dirty`, `removed its clone … (project done, nothing uncommitted or unpushed, no worktrees left)`; the work root was empty | Pass |
| 9 | `beagle crew audit` | Every step | `project.clone`, `lead.start` (error, then ok), `lead.retire`, `worktree.kept` ×2, `worktree.removed` ×2, `clone.kept` ×2, `clone.removed` | Pass |

**Notes.**

- The trust prompt's cursor starts on "No, exit"; the user has to move to
  "Yes, I trust this folder". The start line already says to pick it.
- A pushed branch counts as pushed even after its PR is closed unmerged,
  so its worktree goes. Because the fetch has no `--prune`, a remote
  branch deleted after crew last fetched it still counts too. The commits
  stay reachable on GitHub through the PR (`refs/pull/<n>/head`).
- A second crew on the same machine (another state folder and Rex session)
  lists the first crew's live sessions as `unknown_session … left alone`
  in its sweep and audits them each round. That's harmless (read-only),
  but it adds noise to a test crew's audit log.
- The existing unit tests (`crew/tui/src/tests/workdir.rs`,
  `tests/worktrees.rs`, `tests/prompts.rs`) already cover each case the live
  run went through, so no test was added.

**Cleanup.** The PR was closed and its branch deleted. The Rex session,
temp folders, state and store were removed. Claude Code's trust entry for
the temp clone in `~/.claude.json` was left alone.
