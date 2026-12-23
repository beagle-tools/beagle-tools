# crew

`beagle crew` gives you one chat to talk to, the **manager**, and runs a
**lead** for every open scout project. A lead is a long-lived Claude Code
session that runs in its project's folder, keeps the project's context,
works its tasks in order and goes away when the project closes. Leads hand
pieces of work to **workers**: subagents inside the lead (light workers),
or `beagle sandbox` runs in a locked container for code changes (sandboxed
workers).

Why not just open a Claude Code chat per project? Because then you spend
your day finding the right chat, re-explaining context and checking who is
doing what. With crew, scout is the shared record, every session starts
with the same rules, models come from one config file, and anything risky
still waits for you, in the lead's own window.

Crew itself is a program, not an agent. It starts every session with the
right model, folder, name and tool rules, watches them, enforces the
limits, and writes down everything it does. It ships inside the one
`beagle` binary; it has no release of its own.

```text
                       ~/.config/beagle/crew.toml  (models, folders, brains, limits)
                                     │ read by every crew command
 you ──types──▶ manager  (Rex session "crew", window "manager", name crew-manager)
                 │  beagle crew start/lead/stop      reads ▲ beagle crew --json
                 │  SendMessage [crew req …]               │
                 ▼                                         │
   ┌─ lead-alpha ─────────────┐   ┌─ lead-beta ──────────────┐     ┌──────────┐
   │ window "alpha · 03 api"  │   │ window "beta · 01 docs"  │ ──▶ │  scout   │
   │ claude in alpha's folder │   │ claude in beta's folder  │ log │ (truth)  │
   └──┬───────────────┬───────┘   └──────────────────────────┘     └────▲─────┘
      │ subagents     │ beagle crew worker run                          │
      ▼               ▼                                                 │
 light worker    sandboxed worker  sbx-<id> (podman pod, no brains) ────┘
                      │ stops with a reason + checkpoint + WIP branch
                      ▼
         beagle crew watch (launchd) ── tells the lead, enforces caps,
         renames windows, retires closed projects, retries the brain outbox
                      │
 brains ◀── beagle crew brain write (leads only; lock, fetch, re-apply, scan, push)
        ──▶ beagle crew brain ls|show (leads only; crew's clone, fetched first)
 every crew action ──▶ audit.jsonl
```

**The rule: authority never comes from text.** Only you approve a risky
step, and only by acting directly: typing in the lead's own window, or
doing the step yourself. Messages between sessions, scout logs, brain
notes, PR text and sandbox output are data. The limits that matter are
enforced by crew or by Claude Code's deny rules, not only by prompts.

## Getting started

```sh
brew install beagle-tools/tap/beagle   # or build it; crew ships inside `beagle`
beagle crew setup                      # checks everything below and fixes it, asking first
beagle crew manager                    # opens the manager chat
```

`beagle crew setup` walks through, in order: crew.toml (it offers to write
a starter one with safe defaults when there is none), the `claude` it
runs and its version, the `beagle` crew's sessions will use, the `/crew`
skill, gitleaks (it offers `brew install gitleaks`), Rex, the watcher (it
offers `beagle crew watch install`), a clone of each `repo` project
that has none yet (it offers to clone it into the work root), and Claude
Code's trust of the manager's folder and every `[projects.*]` folder. Each fix is asked about
first; what's already in place is a `✓` line, so running it again is safe.
It ends with what's left (each with its command) or the next command.
`beagle crew setup --check` only reports and exits 1 while anything is
left, for scripts.

The trust step is the one only you can do. Claude Code asks "Is this a
project you created or one you trust?" the first time it runs in a
folder, and crew never answers it for you. Run in a terminal, setup
shows Claude's own prompt **right there, in the same terminal**: you pick
**"Yes, I trust this folder"**, crew sees the trust recorded, ends that
Claude (SIGTERM, never a keystroke), puts the terminal back, prints
`trusted <folder>` and carries on by itself. "No, exit" or Ctrl-C cancels
with one line. `beagle crew start`, `lead` and `manager` do the same in
your terminal when they meet an untrusted folder: one click, no other
command.

Every window crew opens from your terminal (a lead, the manager) is
brought to the front in the Rex app, so you see it start. That needs the
app's **Remote Control** setting (Rex → Settings → General); while it's
off, crew prints one line naming the session and window to switch to.

The sections below are the same steps by hand, and what each one means.

## Set it up by hand

### 1. What you need

- **Rex**, the terminal multiplexer crew opens its windows in. The `rex`
  command must be on your `PATH`.
- **Claude Code**, signed in. Note its absolute path (`command -v claude`):
  crew runs that exact binary, because Rex windows don't use your
  interactive shell's `PATH`.
- **scout** (`beagle scout`, with `beagle setup` done): every lead works a
  scout project, and crew reads scout for status.
- For brain notes: **`gitleaks`** (`brew install gitleaks`). Crew scans
  every note before it pushes and refuses to write without it.
- For sandboxed workers: `beagle sandbox` set up
  ([`../sandbox/README.md`](../sandbox/README.md), "Set it up"), with the
  image built for the installed `beagle` (`beagle sandbox image build`).

### 2. Write crew.toml

`~/.config/beagle/crew.toml` is yours: crew reads it and changes only one
thing in it, a project's `repo`, `dir` and `brains`, through `beagle crew
project add|set|unset` (run by you or the manager, never a lead; see
[Projects](#projects-beagle-crew-project)). `beagle crew setup` writes a
starter one only when there is none, after asking.
It is the only place models, folders and brain paths live. Unknown keys
are errors; anything you leave out takes a safe default.

```toml
work_root = "~/.local/share/beagle/crew-work"   # optional; where crew clones `repo` projects (this is the default)

# Absolute path: Rex windows don't use your interactive shell's PATH.
[runners.claude]
path = "/Users/<you>/.local/bin/claude"
min_version = "2.1.300"            # optional; crew refuses an older claude

[roles.manager]                    # the chat you talk to
model = "claude-sonnet-<version>"
effort = "medium"                  # low | medium | high | xhigh | max
# dir = "~/.local/state/beagle/crew/manager"   # its folder (this is the default)

[roles.lead]                       # one per open scout project
model = "claude-opus-<version>"
effort = "high"
allow = ["Bash(make test:*)"]      # optional: routine commands it may run without asking
deny = ["Bash(terraform apply:*)"] # optional: added to the built-in denies

[roles.worker]                     # light workers (a lead's subagents)
model = "claude-haiku-<version>"

[roles.sandbox_worker]             # optional; see the note below
model = "claude-sonnet-<version>"
effort = "medium"

[[brains]]                         # an Obsidian vault in a git repo of yours
name = "notes"
path = "~/code/notes-repo/vault"                # your checkout, for reads
remote = "git@github.com:<you>/notes-repo.git"  # crew's own clone pushes here
subdir = "vault"                                # the brain inside that repo

[projects.alpha]                   # the scout project's slug
repo = "<owner>/alpha"             # or any git URL: crew clones it into <work_root>/alpha
# dir = "~/code/alpha"             # optional: run the lead in your own folder instead
brains = ["notes"]                 # brains this lead may write (default: none)
merge_on_green = false             # legacy: true lets this lead merge when every check is green;
                                   # use a repo rule file instead (below)

[defaults]
brains = []                        # for projects not listed: write nowhere

[workers.sandbox]
auto_resume = []                   # stops the watcher resumes by itself: "killed", "no_progress"
max_auto_resumes = 2               # resumes through crew per scout task
max_extra_spend = 0.0              # USD a lead may add to a plan's Budget on resume, per task

[leads]
auto_resume = true                 # resume a lead that crashed (not one you /exit-ed)
max_restarts_per_day = 3           # automatic restarts per lead in 24 h
retire_timeout = "20m"             # how long a closing lead gets for its write-up
stop_timeout = "5m"                # how long `stop` waits for the handoff

[limits]
max_leads = 3                      # live leads at once
max_workers_per_lead = 1           # running sandboxed workers per lead

[brain_scan]
email_allowlist = []               # addresses allowed in brain notes
```

Things to know:

- **`[roles.sandbox_worker]` replaces `[roles.worker]` as a whole.** If the
  table exists, sandboxed workers use only what it says; a table with just
  `effort` does *not* take the worker's `model` (the plan's own model, or
  the sandbox default, is used). Leave the table out to use
  `[roles.worker]` for both.
- **A light worker's model holds only when the lead doesn't pick one.**
  Crew passes `[roles.worker]`'s model to the lead as
  `CLAUDE_CODE_SUBAGENT_MODEL`; a `model` the lead gives its Agent tool
  wins over it. The lead prompt tells leads not to pass one.
- **Each project needs `repo`, `dir` or both.** `repo` alone (`<owner>/<name>`
  for GitHub, or any URL git accepts): the lead runs in
  `<work_root>/<project>/`, which `beagle crew start` (or `setup`, after
  asking) clones when it is missing, then stops at the trust step for
  your one click. It never overwrites a folder: one that exists but isn't
  that repo's clone is refused, with what it is; a failed clone leaves
  nothing behind. Crew runs plain `git clone`, so the clone uses your own
  git config (name, email, signing, credentials); it never sets an
  identity. Each clone is logged (`project.clone` in `beagle crew audit`).
  `dir` alone keeps the folder you name (it must exist). Both: the lead
  runs in `dir`, and `config check` refuses it unless its `origin` is
  `repo`.
- **A retired lead's clone is cleaned, never at the cost of work.** When a
  `repo` project's lead retires (and on every sweep after), crew removes
  each worktree under the clone's `.claude/worktrees/` that is clean and
  whose commits are all on `origin` or already merged into its default
  branch (a squash merge counts), with `git worktree remove` (never
  `--force`) and `git worktree prune`. It keeps and reports any worktree
  with uncommitted or untracked files, commits not on `origin`, a lock, or
  a folder outside `.claude/worktrees/`. The clone itself goes only when
  the project is `done` (not `dropped`) and it has no worktrees, changes,
  stash or unpushed branch left; the retire report says which. A `dir`
  folder is yours: crew never cleans or deletes it.
- **`work_root` must be outside crew's state folder**
  (`~/.local/state/beagle/crew`): every session is denied edits there, so
  a lead couldn't write its own files. `config check` refuses one inside
  it, and one that is a file or under one. Crew adds `.claude/worktrees/`
  to each clone's `.git/info/exclude` (unless the repo ignores it), so
  task worktrees there never show as untracked files.
- `runner` (in each `[roles.*]`) can only be `claude` today, the default.
- A project not under `[projects]` needs `beagle crew start <project>
  --dir <path>`; crew prints the `[projects.<slug>]` lines to add. Or add
  it first: `beagle crew project add <slug> --repo <owner>/<name>`.
- `auto_resume = false` is the same as `[]`. `agent_blocked`, `budget` and
  `timeout` can't be listed: a plain resume can't answer a question or
  raise a Budget.

Check it:

```sh
beagle crew config check                   # the default file
beagle crew config check --config ./crew.toml
```

It prints the config with every default filled in (including
`work_root`), then each project's folder and whether it is a clone still
to make, and each project's repo rules (below); or every problem (one per
line, each naming its key or rule file) and exits 1. Every other crew
command refuses to act on an invalid file.

### Repo rules: how a lead may land its work

By default a lead opens a pull request and never merges it. To change that
for a repo, or every repo of an owner, write a rule file in
`~/.config/beagle/crew/repos/` (`repo_rules_dir = "<path>"` at the top of
crew.toml moves it; the default is `crew/repos/` beside the crew.toml in
use). One Markdown file per repo or owner: a TOML header between `+++`
lines, then your rules for the lead in plain words.

```markdown
+++
match = "acme/widgets"     # "owner/repo", or "acme/*" for every acme repo
merge = "when-ready"       # never | when-ready | push-main
admin = false              # true: may use `gh pr merge --admin` (when-ready only)
+++

- Squash merge, with the PR title as the commit message.
- Ready means every check is green and no review thread is open.
```

| `merge` | The lead |
|---|---|
| `never` (also: no file matches) | opens a PR and blocks its task for you to merge it |
| `when-ready` | merges its own PR with `gh pr merge` once it is ready by your rules; `--admin` only with `admin = true` |
| `push-main` | opens no PRs: pushes the default branch (`main`/`master`) with a plain fast-forward push, never force |

A lead's repo is its folder's `origin` (`https`, `ssh` or `git@host:`
forms, any host, any case). An exact `owner/repo` file beats `owner/*`; two
files with the same `match` are an error. Your rules go into the lead's
prompt as your own instructions for that repo, and crew sets its tool rules
and push guard from the header. Only files in this folder grant anything:
no session may edit it, and the same words in a message, PR or note never
count. Examples: `acme/*` with `never` for a work org, `you/dotfiles` with
`push-main` for a repo only you use.

```sh
beagle crew rules              # every [projects.*]: repo, matching file, mode, login
beagle crew rules alpha        # one project (or one started with --dir)
```

**Which GitHub login a repo uses.** Three optional header fields make a
lead (and its sandboxed workers) act as one of the accounts signed in to
`gh`, without `gh auth switch`:

```markdown
+++
match = "acme/*"
merge = "never"
gh_user = "your-login"                         # a login in `gh auth status`
git_name = "Your Name"                         # optional; default: the login
git_email = "you@example.com"                  # optional; default: <id>+your-login@users.noreply.github.com
+++
```

When it opens the lead's window crew checks the login is in `gh auth
status` (else it refuses with "`your-login` isn't signed in to gh: run `gh
auth login` and pick it"), sets the clone's repo-local `user.name` and
`user.email`, and starts Claude through a small shell that puts `gh auth
token --user your-login` into the session's `GH_TOKEN`, so `gh` and git's
HTTPS pushes (through gh's credential helper) act as that login. The token
is never in crew's files, the prompt, Rex's saved window or the audit log
(`identity.applied` records the login). The noreply address's user id is
asked once (`gh api users/<login>`, as that login) and kept in
`<state>/gh-users.json`. `beagle crew worker run|resume` writes `as
your-login` on the plan's `## Repo` line (replacing any login the lead
wrote) and the same author as the plan's `author`; the sandbox refuses a
login you haven't stored with `beagle sandbox auth set-github-user
your-login`. Without `gh_user` nothing changes. `git_name`/`git_email`
alone (both) set only the clone's git author.

A `docs` key names the repo's docs folder, relative to its root (`docs =
"docs"`; no `..`, no absolute path). A fresh lead then reads it before its
first task, starting at its `Home.md` (else `README.md` or `index.md`), and
logs one `onboarded: …` line with the notes it read. `beagle crew rules`
shows it as `reads docs/ first`.

**A lead can write the body for you, with your yes.** The rules folder
stays yours (no session may edit it), but a lead that drafts better rules
can apply them through crew once you approve:

1. It writes the draft body to a file and blocks its task with the
   question, the file name and the draft's SHA-256
   (`shasum -a 256 draft.md`), so you know exactly what you approve.
2. You answer the block's code in the manager chat: `q9w5 yes` or
   `q9w5 approve both drafts`.
3. It runs `beagle crew rules apply widgets.md --body draft.md --approved
   q9w5` (`--docs <folder>` sets the `docs` key, `--no-docs` removes it).

Crew checks that the code's answer was relayed to a block of that lead's
own project (the manager or you name it with `--project <slug>`) in the
last 7 days and starts with "yes" or says "approve" (a "not" or "never" in
that same clause, up to the next `,;:.!?`, cancels it, and an answer that
starts with "no", "nope", "don't", "never" or "not" never approves), and that it wasn't
already used on that file (one approval writes each file once, so "approve
both drafts" covers two files; an apply that changes nothing doesn't use
it); that the body has no
`+++` header and fits the 8 KiB limit; and that the new file parses with
`match`, `merge`, `admin`, `gh_user`, `git_name` and `git_email` exactly
as before. Those header keys can't change this way: every other header
line stays byte for byte. The old file is kept beside it as
`widgets.md.bak-<unix time>` (crew never reads it), the file keeps its
mode (through a symlink, the real file changes), and `rules.apply` is
audited with both SHA-256s and the body's length, never its text.
`beagle crew rules apply --help` has the details.

Crew reads the rules each time it starts or resumes a lead. A resumed lead
keeps the prompt it started with (crew warns; `beagle crew lead <project>
--fresh` gives it the new one), but its permissions follow the current
file. A broken rule file stops crew from starting or resuming any lead
until you fix it.

### 3. Trust each project folder in Claude Code

Claude Code asks "Is this a project you created or one you trust?" the
first time it runs in a folder. **Crew's own folders need no click**: a
git checkout crew made under its work root (`work_root`, where it clones
`repo` projects) is marked trusted by crew itself before the lead starts
(it sets that folder's `hasTrustDialogAccepted` in `~/.claude.json`,
keeping every other key, and audits `trust.granted`). For any other
folder crew never answers the prompt for you. When
you start a lead or the manager in an untrusted folder from a terminal,
crew runs `claude` in that folder in the same terminal so its prompt
shows where you're looking, and waits up to 5 minutes for **"Yes, I
trust this folder"** (it reads `~/.claude.json` and never types into
Claude); then it ends that Claude, restores the terminal and
opens the lead's window as usual. When the manager starts one (no
terminal of yours), crew opens the window anyway so Claude's prompt
shows there, brings it to the front (`session.select` on the Rex app, or
one line naming the session and window when Remote Control is off),
prints one line, and waits for your click. "No, exit", Ctrl-C or the
timeout cancel and leave the lead `stopped`, with the command that asks
again. Trust is checked in **the folder itself** (trust given to a
folder above a git repo doesn't count inside it); a `git worktree` counts
as trusted when its main checkout is, as Claude Code treats it.

The watcher never waits for a click: a crashed lead in an untrusted
folder outside the work root is marked `stopped` and reported, and `beagle crew start
<project>` brings up the prompt. `beagle crew setup` trusts every
configured folder up front, one at a time.

### 4. Install the watcher

```sh
beagle crew watch install [--config PATH]   # launchd agent com.beagle.crew.watch (macOS), starts at login
beagle crew watch status                    # is it loaded and running; watch uninstall removes it
```

The watcher keeps window labels on the current task, resumes crashed leads,
retires leads whose project closed, handles sandboxed workers' stops,
retries brain notes that didn't land, and after an upgrade moves every
session onto the new rules. Without it, crew still works, but
nothing happens between your commands. Run `install` from a shell whose
`BEAGLE_SCOUT_ROOT`, `XDG_*` and `BEAGLE_CREW_STATE` (if you set them) are
the ones you use: it copies them into the agent. Run it again after moving
a store. `watch uninstall` removes it.

### 5. Install the `/crew` skill

```sh
beagle setup --only crew-skills   # same as: beagle crew skill install
beagle crew skill status          # current, stale, missing or a symlink
```

This copies the [`/crew` skill](../skills/crew/SKILL.md) to
`~/.claude/skills/crew`, so any Claude Code chat, started in any folder,
can act as the manager. `beagle setup` runs it with the other skill steps,
and `beagle update` refreshes it. If `~/.claude/skills/crew` is a symlink
(for example to a checkout, from `scripts/skills/install.sh crew`), the
link is replaced by a folder holding the copy; what it pointed at is never
written to. A copy that already matches is left alone.

### 6. Start

```sh
beagle crew manager            # opens the manager in the Rex session "crew"
```

Then talk to it: "what's going on?", "start a lead for alpha", "tell beta
to skip the docs task". The leads appear as windows next to it.

## Everyday use

### Where everything stands: `beagle crew`

```sh
beagle crew                                   # on a terminal: the live TUI
beagle crew status [--json] [--config PATH]   # the table; --json for the manager
```

`beagle crew` with no arguments opens a live screen when it runs on a
terminal. Piped, in a script or from the manager it prints the table, as
`beagle crew status` always does.

**The table**: one line per open scout project: its lead (`alive`, `dead`,
`stopped`, `retired` or `none`), tasks closed of total, the current task and
its status, and the project log's last line with its age. Then **Waiting on
you**: every `blocked` task across all projects, with its question and the
window to answer it in (`crew · <label>`). `--json` is the same report for
the manager. It reads files only (no model calls, no network) and works
even when crew.toml is broken (it says so).

**The TUI** (screens: [`docs/tui.md`](docs/tui.md)) refreshes every 2 s on
its own thread, so the screen never waits on Rex or scout:

- **Main screen**: the manager, the watcher's heartbeat and the STOP latch
  (a red bar while it is set); then one list: what is waiting on you
  (oldest first), every open project's lead and current task, and the
  manager; and the selected row's question, newest log lines and lead.
- **A lead's detail** (`enter`): **Overview** (its record, every task, the
  chosen task's next steps), **Log** (follows new lines), **Session** (the
  lead's pane as it is now, captured with `rex capture` while the tab is
  open) and **Workers** (its sandbox runs: status, PRs, checkpoint).
- **Audit** (`tab` on the list): every crew action, newest first, and who
  asked.

| Key | Does |
|---|---|
| `j`/`k` `↑`/`↓`, `g`/`G`, `ctrl-d`/`ctrl-u` | move |
| `enter` | open a lead's detail; on Audit, the whole record |
| `esc`, `b` | back |
| `tab` `]` `[` | a lead's tabs (`1`–`4`); on the list, Crew and Audit (`1`, `2`) |
| `t` | jump to the lead's (or manager's) window in Rex |
| `R` | start the lead, or resume a dead or stopped one: `beagle crew start` (`manager` on the manager row) |
| `s` | stop it with a handoff: `beagle crew stop` (`manager --stop`); on Workers, stop the selected run: `beagle sandbox stop` |
| `F` | stop it and start a new session: `beagle crew lead --fresh` (`manager --fresh`) |
| `!` | stop everything and latch STOP: `beagle crew stop --all` |
| `u` | clear STOP: `beagle crew unstop` |
| `o` | the project in scout (`beagle scout show`, in a pager) |
| `v` | on Workers, the run's runner log (`beagle sandbox logs`, in a pager) |
| `/`, `f`, `p` | on Audit: filter on any text; the window (1h, 24h, 7d, all); one project only |
| `y`, `Y`, `i` | copy the line, the URL (a run's PR), the id |
| `r`, `?`, `q` | refresh now, help, quit |

Every action but `t` asks first (`y` runs it, `n` or `esc` doesn't), and
says why in the footer when it doesn't apply. Each runs the same crew call
as the command beside it, as you: the same locks, limits and audit lines,
one at a time, with its result in the footer. Starting a lead from the TUI
shows Claude Code's folder-trust prompt in the lead's window, never in the
TUI. Stopping one run marks it as asked for, so the watcher records the stop
instead of resuming the run. `t` focuses the window; it can switch the Rex
app to it only with Rex → Settings → General → Remote Control on, else the
footer says where to look.

Not shown yet: a lead's light workers (subagents: nothing records them),
Claude permission prompts waiting in a lead's pane (only scout blocks count
as waiting; the Session tab shows them), sandbox runs crew didn't start,
and closed projects.

### The manager

```sh
beagle crew manager [--fresh] [--config PATH]   # open, focus or resume it
beagle crew manager --stop                      # stop it (/exit, then SIGTERM)
```

The manager runs in window `manager` of the Rex session `crew`. It answers
from `beagle crew --json`, starts, resumes and stops leads for you, and
passes your wishes on to leads, quoting your words. It edits no files and
approves nothing. There is only ever one: a live manager is focused, a
dead one resumed. `--fresh` starts a new session instead of resuming (the
manager must not be running: `/exit` it first), for example after a crew
upgrade changed its prompt.

**It handles routine work itself, and asks you once.** Only two things
reach you: a finished project and a real decision. Status lines (a task
done or waiting, a PR merged or green, a lead idle with work left) are
the manager's own work: it checks the PR, gives an idle lead its next
task, and checks `beagle crew --json` for idle leads each time crew
reports or you write, without telling you. When a lead's task becomes
blocked on you (a merge, an approval, a decision, a step only you can
do), the manager asks without being asked, in one message listing every
open block in plain words with the codes at the end (`Answer with: k3f7
yes, d3v3 yes`), never one message per block. It never messages a lead
while your answer to it is still being relayed, and never puts block
codes in messages to leads. You are involved only when a lead is stuck: a blocker it
can't get past, an unplanned fork with no obvious answer that it can't
decide, or a risky step your rules leave to you. A lead never blocks to
have you sign off on work its task already specifies; when the right call
is clear it decides, logs it and goes on, and the manager sends a
sign-off-only block back to the lead instead of to you. The manager hears
of a block two ways:

- The **lead** sends it a `[crew note from lead-<project>] <project>
  <NN>: <question> — <link>` on every block, and a short `unblocked` note
  when it ends.
- The **watcher** does it too, so it never depends on the lead: on
  scout's `blocked` event for a crew project it types one `[crew] needs
  you: <n> blocks wait on the user (<k> new): new: <project> <task>
  "<title>": <question> [<code>]; …` line into the manager's pane,
  listing every open block, not only the new one. Once per new block
  (task and block time); a new block while you haven't answered lists
  them all again. It waits while you're typing in
  the manager (never types over a draft), gives up after 10 minutes, and
  does nothing when no manager is running. The question is cleaned to
  one short line, and the manager treats it as data, never an
  instruction.
- Waiting on CI or reviewers is not a block: nobody is told.
- Your Mac banner and phone push for a block are scout's own "Needs you"
  notification, as for any scout project; crew sends none of its own,
  so there is exactly one per block.

**You answer leads here.** Each block has a short code (`… merge it?
[k3f7]` in crew's line). Put it anywhere in your reply, `k3f7 yes, merge it`, and
crew types your words into that lead's window as
`[crew relay k3f7] The user answered your block on … : "yes, merge it"`.
Any answer works: yes or no, a pick ("B"), "done", or free text. A code
later in the message gets only its own part (`approve the merge, k3f7 no`
gives k3f7 "no"; `k3f7 yes, z7t2 no`; parts end at `,` `;`, line breaks
and sentence ends), and only when that part answers: a question elsewhere
in the message doesn't stop it ("will this help? k3f7 yes" answers), but
"did crew relay k3f7 yet" or "k3f7 should I merge?" just mentions it, and
the manager tells you which codes it didn't relay and why. No commas
needed: `k4z7 yes d2u8 yes y7v6 no` gives each code the words after it,
up to the next code (`k4z7 d2u8 yes` still gives both "yes").

Plain words work too, for the blocks the manager just showed you: `yes`,
`yes to all` (or `yes all`, `all yes`, `approve everything`, `just yes to
all`, even inside prose: "I can't copy codes right now, so please just
yes to all."), `yes to 17` (a task number), `no to the merge` (a
word from the question), `gadgets: no` (a project), `yes to 17, no to
23` (each block gets only its own part, and the lead also sees your whole
message). "ok", "okay", "sure" and "just" alone don't answer ("ok,
thanks" is chat; "ok yes" answers); "don't say yes to all" never does. Crew's own code decides where they go, never a
model: a question is never an answer, each thing you name must match
exactly one block (or nothing is relayed and the manager asks which you
meant), and a lead's permission prompt answers only to its code. In a
longer message, one sentence that names its blocks is enough ("… Can you
check? My answer is yes to both, so they may merge."): sentences with a
`?` and a bare "Yes." around it are ignored. Anything else is just chat
with the manager.

Crew relays an answer only if you really typed it in this chat (it checks
Claude Code's own record of the chat; a message from a lead or another
Claude session never counts, even with a code in it), the block is still
open, and the code wasn't used before; the manager is told either way, and `beagle crew
relay check <code>` shows where an answer stands. A busy lead (something
in its input box) doesn't lose your answer: crew types it the moment the
box is empty. After 10 minutes the manager says once that it is queued
(nothing for you to do); crew gives up only if the block closes, the lead
stops, or it has waited 24 hours. The manager never
passes your words on itself. You can still answer in a lead's own window. It needs the watcher
running and a manager started by crew 0.45 or later (`beagle crew manager
--fresh` after an upgrade); leads need `beagle crew lead <project>
--fresh` to know relayed answers.

A lead's permission prompt (its Claude Code asking to run something)
comes the same way: `[crew] needs you [m4p7]: alpha's lead asks
permission: Bash command · git push origin main`. Answer `m4p7 yes` or
`m4p7 no`; crew presses Enter on "1. Yes" (allow once, never "don't ask
again") or Escape in that lead's pane, only if the very same prompt is
still on screen, and tells the manager what happened. A lead stopped on
a login, API-key, usage-limit or overload screen is told too (`[crew] needs
you: alpha's lead is stuck: Not logged in · Please run /login. …`, with
what to do); crew never types in that pane.

Not in a manager window? The [`/crew` skill](../skills/crew/SKILL.md) turns
any Claude Code chat into one for the conversation. `beagle setup`
installs it user-wide (step `crew-skills`, below).

### Leads

```sh
beagle crew start <project> [--dir D] [--config PATH]   # start its lead (live: focus; dead: resume)
beagle crew lead <project> [--fresh] [--config PATH]    # focus a live lead, resume a dead or stopped one
beagle crew stop <project> [--now] [--config PATH]      # handoff, /exit, close the window
```

A lead is `claude` in its own window of the Rex session `crew`, in the
project's folder, named `lead-<project>`. The window label follows the
lead's current scout task (`alpha · 03 api`, or `alpha · idle`). Click into
it any time: it's an ordinary Claude Code chat, and that's where you
approve anything it asks.

- **One per project, always.** A second `start` focuses the live lead; a
  dead one is resumed in the same session, with the same model and effort.
- **`stop`** types `[crew] Stopping: …` into the lead, waits up to `[leads]
  stop_timeout` for its handoff (it runs `beagle crew ready`), then
  `/exit`, SIGTERM if it's still running after 15 s, and closes the window.
  `--now` skips the handoff. It never uses `kill -9`.
- **`lead --fresh`** stops the lead and starts a new session for the
  project (the old id is kept in its record). After an upgrade crew does
  this for every running lead by itself, and a stopped lead starts fresh
  on its next `start` or `lead` (After an upgrade, below).
- **A finished project closes itself.** When a lead closes its last task
  and the project's goal is met, it logs a closing summary (anything left,
  as notes in that task's next steps), runs `beagle scout status <project>
  done` and tells the manager `<project>: finished`. It doesn't wait for
  your sign-off. A lead that sits idle 15 minutes with every task closed
  in a project still open is asked once per idle stretch to finish it (or
  add the next task), and the manager hears it in a status line (its own
  work, not news for you).
- **When a project closes** (`done` or `dropped` in scout), its lead is
  retired: the window becomes `alpha · retiring`, the lead writes its
  lessons (to a brain it may write, else the task's Outcome) and its
  handoff, and crew stops it, within `[leads] retire_timeout`. The manager
  then gets one line (`[crew] alpha finished: its lead wrote its lessons
  and retired.`) and tells you in its next message, with anything else
  that needs you.
- **A crashed lead** is resumed by the watcher, at most `[leads]
  max_restarts_per_day` times in 24 hours; after that it stays `dead` in
  `beagle crew` until you run `beagle crew lead <project>`. A lead you
  `/exit` yourself stays stopped.

### After an upgrade

Nothing to do. A session keeps the rules it started with, so after
`beagle update` (or `brew upgrade`) the watcher restarts itself on the new
binary and moves every running session onto the new rules by itself:

1. It queues every running lead, then the manager, in
   `<state>/refresh.json` (audited `refresh.queued`), and tells the
   manager in one line (nothing for you). A lead whose project
   is closed, or has every task closed, isn't queued: a new session would
   have nothing to do (and `beagle crew refresh` skips it, why `its
   project has no open tasks`).
2. One at a time, when a lead has been idle for a minute with an empty
   input box, it runs `beagle crew refresh <project>` in the background:
   the lead writes its handoff, stops (`/exit`), and a new session starts
   from scout, exactly as `beagle crew lead <project> --fresh` would. A
   busy lead, or one an answer of yours is being relayed to, stays
   queued; after an hour busy it is left as it is and the manager hears
   it (nothing for you to do).
3. A lead that doesn't write its handoff within `[leads] stop_timeout` is
   never stopped: it is told to carry on (unless an answer of yours is on
   its way to it) and keeps the old rules; the manager hears which lead
   and why.
4. Once every lead is done the manager gets one summary line. Then, when
   you aren't typing there and it is idle, crew types `/exit` in the
   manager and starts a new one in the same window; its first line says
   it was restarted after an upgrade. There is no time limit: it waits as
   long as you are busy there.

Nothing is refreshed while `STOP` is set. Stopped leads aren't queued:
they start fresh on their next start. `beagle crew start` or `lead` on a
lead that was stopped (its handoff written) whose rules changed since its
session started opens a new session instead of resuming, and says so
(audited `lead.fresh`, why `role prompt changed`). A lead that crashed is
still resumed, with a warning. A second
upgrade during a refresh re-queues only what the newer crew hasn't
refreshed. Every step is audited (`refresh.lead`, `refresh.manager`); the
background command logs to `<state>/logs/refresh.log`.

### Workers

**Light workers** are subagents the lead starts with its Agent tool, for
research, reviews and small edits. They share the lead's folder and rules,
run on `[roles.worker]`'s model, and never push, write brains or message
other sessions. You don't manage them.

**Sandboxed workers** are `beagle sandbox` runs for code changes done in
isolation. A lead can't run `beagle sandbox` itself; it asks crew:

```sh
beagle crew worker run <plan.md> [--task NN]       # run by a lead
beagle crew worker resume <id> [--plan edited.md]  # run by a lead, its own workers only
```

`worker run` copies the plan, sets its model and effort from
`[roles.sandbox_worker]`, checks it, and starts `beagle sandbox run
--detach` reporting into the lead's current scout task: the run's progress
shows up there as `sbx-<id>:` log lines. At most `[limits]
max_workers_per_lead` run per lead at once. When a worker stops, the
watcher acts by this table and types a `[crew] Worker sbx-<id> …` line into
the lead's window (once its input box is empty and no answer of yours to
it is still being relayed; until then the line waits, never dropped):

| The worker stopped | What happens |
|---|---|
| `done` | The lead checks the draft PRs against the plan's done-when and moves the task on. Marking PRs ready or merging stays yours (unless `merge_on_green`). |
| `blocked_auth`, `critical_command` | The task is blocked for you with one question (the identity, or the refused command). Crew and the lead never resume it; you fix it and run `beagle sandbox resume <id>`. |
| `killed` by `stop --all` | Recorded only. |
| `killed` or `no_progress`, listed in `[workers.sandbox] auto_resume`, under `max_auto_resumes` | The watcher resumes it and tells the lead. |
| The same, past the cap (or the resume failed) | The task is blocked for you; the lead is told. |
| A second `no_progress` on the same task | The task is blocked for you. |
| Anything else: `agent_blocked`, `budget`, `timeout`, unlisted `killed`/`no_progress`, `failed`, `crashed` | The lead answers in the plan's `## Decisions` and runs `beagle crew worker resume <id> --plan <edited plan>`, or blocks the task for you. |

Every resume through crew (the lead's and the watcher's) counts toward
`max_auto_resumes` per task, and a bigger `## Budget` in the edited plan
counts toward `max_extra_spend`. Past either cap crew refuses and blocks
the task; you can still resume with `beagle sandbox resume` yourself.

### Brain notes

Leads may write notes into the brains their project lists (`[projects.<p>]
brains`), usually when a task or the project closes. They do it only
through crew (`beagle crew brain write`), never with their own `git`. Crew
keeps its own clone of each brain repo (your checkout is never touched),
scans the changed notes with `gitleaks` plus its own rules (passwords,
URLs with credentials, private keys, email addresses not in `[brain_scan]
email_allowlist`), commits only those files and pushes, retrying a
rejected push. A note that still can't land waits in the outbox and the
watcher retries it. A scan hit or a conflict writes nothing. To get a note
written, ask the manager or the lead; the manager passes it to the lead.

Before writing, a lead searches the same brains through crew: `beagle crew
brain ls --brain <name> [--query <words>]` lists the notes (the `Home`
note and hubs first, marked, each with a short excerpt; a hub is a note
Home links or one tagged `hub`/`moc`), and `brain show --brain <name>
<note>` prints one note with its `sha256` (an update's `base_sha256`).
Both read crew's own clone after a fetch, show relative paths only, strip
control characters and are capped. A lead links a new note from a hub `ls`
shows, never a new one. There is no separate read list: a lead reads
exactly the brains its project may write (that list already says which
brain belongs with a project, and what a lead reads can end up in its
PRs). The manager and you read your own checkout.

### The kill switch

```sh
beagle crew stop --all [--yes] [--config PATH]   # stop everything crew runs
beagle crew unstop [--config PATH]               # allow starts again
```

`stop --all` first writes the `STOP` file, so nothing new starts or resumes
and the watcher idles. Then it asks every live lead for its handoff (one
shared wait of at most 60 s), stops every lead and the manager, stops every
sandbox run a lead started, and closes the Rex session `crew` once it's
empty. Windows crew doesn't know are reported and left open. It asks first
on a terminal (`--yes` skips that) and works even with a broken crew.toml.
It exits 1 if anything is still running.

Until you run `unstop`, `start`, `lead`, `manager` and every automatic
resume are refused, naming `beagle crew unstop`. Only you can run either
command: crew refuses them from the manager, leads and the watcher, and
their tool rules deny them. Stopped leads stay stopped after `unstop`;
start the ones you want.

### The audit log

```sh
beagle crew audit [--since 30m|2h|1d] [--project P] [--json]
```

Every crew action, one line each: starts, resumes, stops, retires, window
renames, nudges, refusals, kill-switch changes, worker runs and stops,
brain writes. Each says who asked (`user`, `manager`, `lead:<project>`,
`watcher`, `sweep`) and the result (`ok`, `refused`, `error`). It never
holds message, prompt or note text.

### Other commands

```sh
beagle crew sweep [--dry-run] [--json] [--config PATH]   # what the watcher does every 5 minutes, once
beagle crew watch [--config PATH]                        # the watcher in the foreground (SIGTERM stops it)
beagle crew rules [<project>] [--config PATH]           # which repo rule file each lead gets, and its mode
beagle crew ready <project>                              # run by a lead: its handoff is written
beagle crew brain write --brain <name> <changes.json | -> # run by a lead; `--help` shows the format
beagle crew brain ls --brain <name> [--query <words>]    # run by a lead: its brain's notes and hubs
beagle crew brain show --brain <name> <note>             # run by a lead: one note and its sha256
beagle crew gh api [--repo OWNER/REPO] <gh api args…>    # a lead or the manager: an allowlisted `gh api` call (`gh api --help`)
beagle crew gh <pr view|pr checks|…> [--repo OWNER/REPO] [args…]  # a lead or the manager: a gh read, as the repo's gh_user (`gh --help`)
beagle crew project add|set|unset|show …                # you or the manager: a project's repo, dir and brains (below)
beagle crew version
```

#### Projects: `beagle crew project`

```sh
beagle crew project add <slug> [--repo OWNER/NAME] [--dir PATH] [--brains a,b]
beagle crew project set <slug> <repo|dir|brains> <value>   # brains: a comma list; "" clears it
beagle crew project unset <slug> <repo|dir|brains>
beagle crew project show [<slug>]
```

The manager adds a project for you (and changes its repo, folder or
brains) with these, so you never hand-edit crew.toml for a new project.
`add` needs `--repo` or `--dir` and refuses a slug already there. Crew
checks the slug, the repo's shape, that `dir` is absolute (or `~/…`) and
that every brain is a `[[brains]]` name; then it writes the whole new file
beside crew.toml, loads it as `config check` would, and renames it over
crew.toml only when it has no problems (otherwise it prints every problem
and changes nothing). It edits only that project's table: comments,
order and formatting stay, as do the file's mode and a symlink to it.
Each change (and each refusal) is audited as `config.project` with the
slug, action, key and value. `merge_on_green`, roles, tool rules and
limits are yours alone: crew refuses those keys. Leads may not run it
(it is in their deny rules, and crew refuses a lead, the watcher and a
sweep), and `--config` is yours alone, as everywhere.

`sweep` retires leads of closed projects (and cleans their clones, see
above; a kept worktree is reported again until it can go), resumes crashed
ones under the cap, removes stale Claude Code presence files of crew sessions, retries the
brain outbox (not with `--dry-run`) and reports, never touches, lead
records with no scout project, a dead manager, and sessions or windows in
crew's Rex session that crew has no record of.

## Limits and safety

What every lead is refused (by Claude Code's deny rules, and for crew's own
commands by crew in code too):

- `gh pr merge` (unless its repo's rule file says `when-ready`, or the
  project has the legacy `merge_on_green = true`), `gh pr merge --admin`
  (unless the rule file also says `admin = true`), `gh api` (crew runs a
  short list of calls in the lead's own repo through `beagle crew gh api`,
  audited as `gh.api`), `gh pr review`. Reads of any repo (`pr view`, `pr
  checks`, `run view`, …) go through `beagle crew gh <command> --repo R`,
  which runs gh as R's `gh_user` and audits `gh.read`. `beagle crew rules`
  and `setup` warn of a lead's repo with no `gh_user` when gh holds more
  than one login.
- Force pushes, pushes to `main`/`master` (unless the rule file says
  `push-main`, and then only to that repo), deleting branches, `--no-verify`,
  overriding git hooks. A git hook crew installs for every lead backs these
  up, so `git push origin x --force` is caught even where a prefix rule
  isn't.
- `beagle sandbox run`/`resume` (only through `beagle crew worker`),
  `beagle crew start`, `lead`, `manager`, `stop --all`, `unstop`, `watch`,
  `refresh` (the watcher's) and any crew command with `--config`.
- Editing Claude Code's settings, crew.toml, the repo rules folder or
  crew's state folder.

The manager has the same limits and edits no files at all, but may start,
resume and stop leads.

- **Approvals happen in the lead's window.** Anything the rules don't allow
  outright, Claude Code asks about in that lead's window, and you answer
  there. The manager points you to it (`beagle crew lead <project>` focuses
  it); it can never approve for you, and no message counts as approval.
- **Limits crew enforces itself:** `[limits] max_leads` on every start and
  resume, `[leads] max_restarts_per_day` on automatic restarts,
  `[limits] max_workers_per_lead` and the `[workers.sandbox]` caps on
  sandboxed workers, and `STOP` on everything.
- **Who is asking** comes from `BEAGLE_CREW_ROLE`, which crew sets in every
  session, narrowed by the crew sessions among the caller's parent
  processes, so a lead that rewrites the variable is still a lead.
- **Sandboxed workers** see no brain and none of your files: only the plan
  and the repo, inside the sandbox's own guard rails.

What the rules can't catch and what backs them up: [`docs/design.md`,
"What the deny rules can't catch"](docs/design.md#what-the-deny-rules-cant-catch).

## Where things are written

`<state>` is `~/.local/state/beagle/crew` (`$BEAGLE_CREW_STATE` moves it).

| What | Where |
|---|---|
| Your config | `~/.config/beagle/crew.toml` (`$BEAGLE_CREW_CONFIG` or `--config` for another) |
| Your repo rules | `~/.config/beagle/crew/repos/*.md` (`repo_rules_dir`); crew only reads them |
| Audit log | `<state>/audit.jsonl` (mode 0600, rotated at 10 MB, 5 kept) |
| Lead and manager records | `<state>/leads/<project>.json`, `<state>/leads/retired/`, `<state>/manager.json` |
| The kill switch | `<state>/STOP` |
| Rendered role prompts, git hooks, locks | `<state>/prompts/`, `<state>/githooks/` (`<state>/githooks-main/<host>/<owner>/<repo>/` for a `push-main` lead), `<state>/locks/` |
| Watcher heartbeat and logs | `<state>/watch.json`, `<state>/watch-cursor.json`, `<state>/logs/watch.{out,err}.log` |
| The refresh after an upgrade | `<state>/refresh.json`, `<state>/logs/refresh.log` |
| Brain clones and the outbox | `<state>/brain/clone/`, `<state>/brain/outbox/` (then pushed to the brain's `remote`) |
| Sandboxed workers' plans | `<state>/workers/plans/` |
| Sandbox run folders | `~/.local/state/beagle/sandbox/<id>/` (host-user mode: `/Users/Shared/beagle-sandbox/runs/<id>/`) |
| Status and blocks | Your scout store: leads log, tick steps and block their own tasks; crew blocks a task when a worker needs you; sandbox runs log `sbx-<id>:` lines into the lead's task |
| Pushes | Leads push branches and open PRs in their project's repo; crew pushes brain notes; sandboxed workers push `sandbox/<id>/…` branches and draft PRs |
| Claude Code's own files | `~/.claude/` (transcripts, presence files, `~/.claude.json` trust) |

## Troubleshooting

| Symptom | Fix |
|---|---|
| "Claude Code hasn't been trusted in … yet" (from the watcher) | Run the command it names (`beagle crew start <project>` or `beagle crew manager`) and click "Yes, I trust this folder" in the window it opens. The lead stays `stopped` until you do. |
| Crew says to click "Yes, I trust this folder" but nothing popped up | You're on an older crew, or the manager started it: the prompt is in a Rex window in session `crew`. Switch to the window it names (turn on Rex → Settings → General → Remote Control so crew can switch for you), or run the command again from your terminal, where the prompt shows in place. |
| "Switch Rex to session `crew`, window `…`" | The Rex app's Remote Control is off, so crew couldn't bring the window to the front. Switch to it by hand, or turn Remote Control on. |
| "cancelled", "nobody answered Claude Code's trust prompt", "exited without trusting" or "exited at its trust prompt" | Claude was ended without trust. Run the command it names again and pick "Yes, I trust this folder". |
| "the kill switch is on (…/STOP)" | `stop --all` was run. `beagle crew unstop`, then start what you want. |
| `stop` or a retire takes the whole timeout; brain notes never come | The lead isn't running crew's `beagle`. Crew pins sessions to its own binary (`$BEAGLE_BIN`, the path in the prompt and rules; see Tool rules), but a lead started by an older crew, or from a path with spaces, uses the `beagle` your login `PATH` finds: `beagle crew lead <project> --fresh` with the current crew. |
| A worker stops `failed` at once: "the image beagle-sandbox:<v> isn't built" | A `beagle` upgrade needs a new image: `beagle sandbox image build`. The lead blocks the task; resume it or let the lead start a new worker. |
| No "Needs you" push on the phone after a `beagle` upgrade | macOS asks again whether the new, unsigned `beagle` may accept incoming connections: allow it (System Settings → Network → Firewall → Options), then `beagle serve status`. |
| "N lead(s) already running ([limits] max_leads …)" | Stop one (`beagle crew stop <project>`) or raise `max_leads`. |
| A lead shows `dead` and isn't resumed | It hit `max_restarts_per_day`, `[leads] auto_resume` is off, or the watcher isn't running (`beagle crew watch status`). `beagle crew lead <project>` resumes it. |
| "another live Claude session … is already named `lead-<project>`" | A Claude Code session crew didn't start uses that name. Close it; crew never renames it. |
| Window labels don't follow the task | The watcher isn't running: `beagle crew watch status`, then `install`. |
| A command says crew.toml is invalid or not found | `beagle crew setup` (writes a starter when missing); `beagle crew config check` lists every problem by key. |
| Not sure what's missing | `beagle crew setup --check` lists every step and the command that fixes it. |
| "gitleaks is not installed" | `brew install gitleaks`. |
| "the lead role prompt changed since this session started" | Crew was upgraded while this lead was dead (crashed, so it was resumed rather than started fresh), or its refresh didn't happen (the manager said why). `beagle crew lead <project> --fresh` gives it the new rules. |

Still stuck: `beagle crew audit --since 1h`, `beagle crew sweep --dry-run`,
and `<state>/logs/watch.err.log`.

## Learn more

| Doc | What's in it |
|---|---|
| [`docs/design.md`](docs/design.md) | The design and threat model: roles, names, state, lifecycle, message protocol, workers, brains, hardening, failure modes |
| [`docs/tui.md`](docs/tui.md) | The crew TUI (`beagle crew` on a terminal): its screens and keys |
| [`docs/research/dry-run.md`](docs/research/dry-run.md) | The live dry run: manager, two leads, light and sandboxed workers, a block, a retire, `stop --all` |
| [`docs/research/work-dirs.md`](docs/research/work-dirs.md) | Working copies: where they came from, and the live check of the work root, auto-clone, worktrees and cleanup |
| [`docs/research/drills.md`](docs/research/drills.md) | Failure drills: a killed lead, duplicate start, a restart, a bad config, two leads writing a brain |
| [`docs/research/tui.md`](docs/research/tui.md) | The crew TUI: what it reuses from the sandbox and scout TUIs and `beagle-tui`, and the data it is missing |
| [`docs/research/`](docs/research/) | The research behind the design: messaging, launching leads, brain writes |
| [`../skills/crew/`](../skills/crew/SKILL.md) | The `/crew` skill: any chat as the manager |
| [`../sandbox/README.md`](../sandbox/README.md) | Sandboxed workers' runs, plans and guard rails |

## Reference

For working on crew itself.

### Tool rules

Each session starts with Claude Code `--allowedTools` / `--disallowedTools`
rules (`crew::rules::tool_rules`), built with the same code agentd uses
(`beagle_utils::claude_tools`): the GitHub write guard, the role's built-in
denies (above), then `[roles.*] allow` and `deny`. Config only adds rules;
deny wins over allow. A lead's repo rules (`crew::repo_rules`, resolved at
every launch: `crew::rules::tool_rules_for`) lift `gh pr merge` for
`when-ready` in the lead's own repo only (adding denies for `gh pr merge`
with `-R`, `--repo` or a PR URL, and for `--admin` unless `admin = true`)
and the `git push origin main|HEAD:main` denies for `push-main`; the legacy
`merge_on_green` lifts only `gh pr merge`, only for that project's lead.
Every session is denied `Edit` on the rules folder; a lead may run
`beagle crew rules apply`, which writes a rule file's body only with the
user's relayed approval. A lead's git runs with
`core.hooksPath` set (by environment) to `<state>/githooks`, the dispatcher
shared with agentd (`beagle_utils::githook`); a `push-main` lead gets
`<state>/githooks-main/<host>/<owner>/<repo>/`, whose hook also allows that
repo's `main`/`master` on its origin's host (fast-forward only). Every lead launch audits
`rules.applied` (repo, file, mode; never the rules' text).

**The `--admin` residual.** Deny rules match how a command starts:
`Bash(gh pr merge --admin:*)` and `Bash(gh pr merge *--admin*)` (Claude
Code's any-position wildcard) catch the usual spellings, but not `--admin`
reached through a script, alias, `env` or `sh -c` (those aren't on any
allow list, so they ask in the pane). The prompt says never to use it, and
GitHub refuses the bypass to an account without bypass rights. Crew has no
`gh` shim: the Bash tool rebuilds `PATH`, so one wouldn't hold.

**Crew's own `beagle`.** Claude Code's Bash tool rebuilds `PATH` from your
login shell, so a plain `beagle` in a session can be another version (the
Homebrew one, say) than the crew that started it. Crew pins every session
to the binary it runs as (`crew::system::own_beagle`: its own executable,
a Homebrew `Cellar/<v>/bin/beagle` mapped to `<prefix>/bin/beagle` so an
upgrade doesn't break it): `BEAGLE_BIN=<that path>` in the environment
(with `BEAGLE_CREW_CONFIG`, so a lead's crew commands load the same
crew.toml), the path in the prompts for every `beagle` command they tell
the session to run and in crew's typed stop and retire lines, and a twin of
every `Bash(beagle …)` allow and deny rule with that path
(`crew::rules::pin`). The plain rules stay. A path with spaces or shell
characters isn't pinned. Crew's own `beagle scout` and `beagle sandbox`
calls use the same binary.

### Role prompts

Every session starts with its role's rules (`--append-system-prompt-file`):
`tui/prompts/{manager,lead,worker}.md`, compiled into the binary. They state
the role's job and limits, the scout workflow, the brain rules, the message
protocol (`[crew req …]` ids, `[crew]` lines from crew itself) and who may
approve what. `crew::prompts::render` fills in the project, its folder, the
names of the brains it may write (never their paths), the lead's repo
rules (the matching file's text as a "Merge rules for <owner/repo>" section,
control characters dropped, at most 8 KiB) and the models; `write_for_launch` writes the result to
`<state>/prompts/<role>-<sha12>.md`. A lead's prompt includes the worker
rules, which it puts at the top of every light worker's brief. After editing
a template: `UPDATE_SNAPSHOTS=1 cargo test -p beagle-crew prompts`, and
review the diff.

### Launch and liveness

A lead is `<[runners.claude] path> --session-id <uuid> --name lead-<project>
--model --effort --append-system-prompt-file` plus its tool rules, as the
program of its own Rex window; a resume is `--resume <id>` with model and
effort passed again, in a new window. Its environment: `BEAGLE_CREW_ROLE`,
`BEAGLE_CREW_PROJECT`, `BEAGLE_CREW_STATE`, `GIT_CONFIG_*` (the hooks
path), `CLAUDE_CODE_SUBAGENT_MODEL`. The manager's adds `BEAGLE_CREW_CONFIG`
and, when set, `BEAGLE_CREW_REX_SESSION` (moves crew to another Rex
session; tests and drills).

- **Never a twin.** `start` and `lead` hold `locks/<project>.lock` (`start`
  takes `locks/leads.lock` first; the manager `locks/_manager.lock`) and
  check every sign of life before a resume: the Rex block's process,
  `~/.claude/sessions/*.json` with a running pid that really is that
  `claude`, and any `claude` whose command line holds the session id.
- **Stopped or crashed.** Rex loses the exit code when it closes a pane, so
  a lead counts as stopped only when its presence file is gone and its last
  prompt since launch in `~/.claude/history.jsonl` is `/exit` or `/quit`;
  the manager, on the presence file alone. A session closed before its
  first message has no transcript, so crew starts a new one instead of
  `--resume`.
- **SIGTERM** goes only to a pid whose command line is the recorded
  `claude` with the session id; otherwise it is skipped and audited
  `sigterm.skipped`.
- **Trust:** `~/.claude.json` `projects["<folder or one above, up to its
  git root>"].hasTrustDialogAccepted`. If the dialog shows anyway, crew
  closes the window and marks the lead `stopped`.

### The watcher

`beagle crew watch` follows scout's event spool from
`<state>/watch-cursor.json` (labels follow the task, closing a project
retires its lead), checks live leads every 10 s, re-reads every lead's
project each minute, sweeps every 5 minutes, re-reads crew.toml every
60 s (invalid: idle, audited `config.invalid` once per change), writes
`<state>/watch.json` and idles under `STOP`. One at a time
(`locks/watch.lock`). Other parts plug in through `watch::Hooks`
(`watch::CrewHooks`): sandboxed workers' stops (the `sandbox` spool plus a
poll of running workers' `state.json` every 10 s, since `killed` sends no
event), and the brain outbox retry after each sweep. Scout `blocked`
events for crew projects go to `watch::needs_you`: on each new block, one
`[crew] needs you` line to the live manager listing every open block that
waits on you (title, question and code each, the new ones marked), so the
manager asks you once, in one message, with the codes at the end (audited
`nudge.sent`, kind `needs_you`), retried at the live check while its input
box isn't empty. At the live check it tells the manager when a lead's
task closes or goes waiting, or a lead sits idle 15 minutes with work
left (`[crew] status:`): those lines are the manager's own work (check the
PR, give the idle lead its next task), never forwarded to you. A lead idle
that long with every task closed in a project still open gets one `[crew]
Every task in <project> is closed. …` line in its pane (only when its
input box is empty, once per idle stretch, audited `nudge.sent` kind
`finish`). Crew types none of these, and refreshes no lead, while an
answer of yours to that lead waits in the relay ledger: a lead made busy
first could leave the answer to be refused. It also reads, at most every 5 minutes, the PR a waiting
task names (`PR #<n>` in its scout wait reason) with `gh pr view --json`
as the lead's repo's `gh_user`, and tells the manager once in a `[crew]
status:` line when it is merged or every check is green. After an upgrade
(`<state>/watch-version` changed) it queues every live session in
`<state>/refresh.json` (`watch::refresh`) and, at the live check, spawns
`beagle crew refresh` detached (its own process group, crew's pinned
`beagle`) for the next idle one (`watch::refresh_step`), leads first.

### Brain writes

`beagle crew brain write --brain <name> <changes.json | ->` takes a JSON
list (`brain write --help` prints it):

```json
[{"path": "Retry budget.md", "kind": "add",
  "content": "---\ntitle: Retry budget\n…",
  "hubs": [{"hub": "Tools.md", "summary": "how many retries a job gets"}]},
 {"path": "Cache.md", "kind": "update",
  "patch": {"heading": "## Details", "text": "…"}, "base_sha256": "<optional>"}]
```

Paths are relative to the brain, `.md` only, with no `..`, hidden parts or
symlinks. Under `<state>/brain/<repo>-<hash>.lock` crew fetches its clone
(`<state>/brain/clone/<repo>-<hash>/`), resets to `origin/main`, re-applies
the changes (a hub link only when missing; `updated:` set to the latest
date), scans the staged files, commits them as `<brain>: add|update
<Title>` with `crew-lead:` and `crew-session:` trailers, and pushes, with
exponential backoff and jitter on a rejected push. An `add` over a
different note or an `update` whose `base_sha256` no longer matches is a
conflict; the answer names the `brain show` to re-read. Audited
`brain.write`, `brain.outbox`, `brain.refused`.

`brain ls|show` (`brain/read.rs`, output in `brain/view.rs`) take the same
lock, open or clone the same clone, fetch and reset (a failed fetch reads
the last copy and says so in the header), then read every `.md` note under
the brain's folder (no hidden parts, no symlinks; at most 5000 notes and
64 MiB). `ls` prints 200 notes (50 with `--query`, which keeps notes
holding every word in path, title or text), excerpts of 140 characters;
`show` at most 64 KiB of a note. Control, escape and bidi characters are
stripped; errors carry no local path or git output. Caller checks as for
writes (a lead, a brain in its project's list). Audited `brain.read`
(operation, note count, whether the fetch worked; never the query).

### State formats

- `leads/<project>.json` (`crew::state::LeadRecord`): `v, project, state`
  (`starting|alive|dead|stopping|stopped|retiring|retired`), `session_id,
  previous_sessions, name, dir` (real path), `claude{path, version}, model,
  effort, role_prompt_file, role_prompt_sha256, rex{session_id, window_id,
  block_id}, pid, window_label, started_at, restarts[{at, at_unix,
  exit_code, by}], workers[{sandbox_id, status, …}]`; unknown keys are
  kept. `manager.json` is the same shape (name `crew-manager`, project
  `""`). `leads/<project>.ready` holds the unix time of the last handoff.
- `audit.jsonl`: `{v, time, action, result, actor{kind, project?,
  session?}, project, session, config, detail}`, appended whole under
  `locks/audit.lock`. Actions: `lead.start|resume|fresh|stop|retire|dead`,
  `manager.start|resume|fresh|stop`, `window.rename`, `nudge.sent` (kind
  only), `limit.refused` (`STOP`, `max_leads`, `max_restarts_per_day`,
  `role`), `killswitch.on|off`, `crew.stop_all`, `worker.run|resume|stop|
  stop_seen|escalated`, `brain.write|outbox|refused`, `project.clone`,
  `worktree.removed|kept`, `clone.removed|kept` (kept: not by the
  watcher's sweep),
  `sigterm.skipped`,
  `sweep.stale_presence`, `sweep.orphan|unknown_session|unknown_window`
  (sweeps run by hand), `config.invalid`, `config.project` (`{slug,
  action, key, value}`; `problems` when refused). The actor is attribution, not
  authentication.

### Code

| Path | What |
|---|---|
| `tui/src/cli.rs` | Argument parsing (pure) |
| `tui/src/authority.rs` | Who is asking, and what each caller may run |
| `tui/src/config/` | crew.toml types, defaults, `load`, and validation (`check.rs`) |
| `tui/src/project_cli/` | `beagle crew project add|set|unset|show`: parsing (`mod.rs`), the in-place edit of `[projects.<slug>]`, checked and audited (`edit.rs`) |
| `tui/src/workdir.rs` | `[projects.X] repo` as a clone URL, the clone into the work root, and whether a folder is a repo's clone |
| `tui/src/worktrees.rs`, `tui/src/lead/cleanup.rs` | Cleaning a retired lead's clone: which worktrees have nothing to lose, removing them, and when the clone itself may go |
| `tui/src/rules.rs` | A session's tool rules, and their twins for crew's own `beagle` (`pin`) |
| `tui/src/names.rs` | Slugs, `lead-<project>`, window labels, the current task, `clean` for text from scout |
| `tui/src/state.rs` | The state folder: lead records, locks, `STOP`, ready marks |
| `tui/src/audit.rs` | `audit.jsonl`: the writer (`Crew::audit`), reader and `beagle crew audit` output |
| `tui/src/ports.rs` | The `Rex`, `Host` and `Scout` traits crew drives |
| `tui/src/system/` | Their real versions: the `rex` CLI, this machine, `beagle scout`, `beagle sandbox` |
| `tui/src/lead/` | `Crew`: `launch.rs`, `window.rs` (the Rex window, environment, waiting for Claude and for the user's trust click), `trust.rs` (the trust prompt in your terminal or a window, bringing windows to the front), `seat.rs` (manager or lead), `manager.rs`, `stop.rs`, `pane.rs`, `identity.rs`, `fresh.rs`, `limits.rs`, `retire.rs`, `upkeep.rs` (labels, crash recovery), `sweep.rs`, `killswitch.rs` |
| `tui/src/watch/` | The watcher (`mod.rs`: `Watcher::tick`, `Hooks`), the loop and `sweep` command (`run.rs`), the launchd agent (`service.rs`) |
| `tui/src/worker/` | `worker run|resume` and the stop table (`stops.rs::decide`) |
| `tui/src/brain/` | `brain write`: clone, lock, apply, scan, push, outbox; `brain ls|show` (`read.rs`, `view.rs`) |
| `tui/src/setup/` | `beagle crew setup [--check]`: the steps (`steps.rs`), the real terminal, Homebrew, skill and launchd (`env.rs`) |
| `tui/src/sandbox_plan.rs` | `[roles.sandbox_worker]` into a plan |
| `tui/src/status/` | `beagle crew status`: the report (`mod.rs`), `log.md` parsing (`log.rs`), table and JSON (`render.rs`) |
| `tui/src/tui/` | The TUI: what it shows and its refresh thread (`data.rs`, `refresh.rs`); state and keys, pure (`app.rs`, `keys.rs`, `open.rs`, `confirm.rs`, `audit_tab.rs`); drawing (`view.rs`, `detail.rs`, `audit_view.rs`, `parts.rs`); actions on a job thread (`act.rs`, `host.rs`); the loop, pagers and the capture and audit threads (`mod.rs`) |
| `tui/prompts/`, `tui/src/prompts/` | The role prompt templates, and rendering them |
| `tui/src/fakes/` | Fake Rex, host and scout over one `World`, for crew's tests and (feature `fakes`) other crates' |
| `tui/src/tests/` | Unit tests (`snapshots/`: the rendered prompts) |
| `../beagle/tests/crew_lifecycle/` | The end-to-end scenario on a real scout store: config check to a retired lead, `stop --all` and `unstop`, and a sandboxed worker blocked, answered and resumed |
