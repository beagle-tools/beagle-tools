# beagle recap

Get up to speed on a pull request fast. `beagle recap` pulls a PR's metadata
and diff from GitHub, an agent writes a plain-language recap of it, and the
TUI shows them side by side:

- **1 Summary**: what problem the PR solves (one layer down), why it's
  needed, what the fix does, how to review it, and what's left.
- **2 Diff**: the change, rendered by your own `delta` when it is installed
  (side by side, like your git diffs), else a built-in coloured diff. A
  per-file list sits on top; `n`/`N` jump between files.
- **3 Comments**: the PR's open threads from people, one at a time as
  sub-tabs (`n`/`N`; `•` marks unread). Bots, ignored authors and
  automated replies are left out, and resolved threads disappear. Beside
  each thread sits an agent's local review of it (`J`/`K` scroll). Nothing
  is ever posted to GitHub.

While the TUI is open, a background poller checks each PR every 3 minutes —
state (the list stays grouped drafts → open → merged → closed), review
decision and CI — and shows them as badges. Comment threads sync every 5
minutes and on `r`.

```sh
beagle recap new https://github.com/<owner>/<repo>/pull/<n>   # pull a PR (needs gh)
beagle recap                                                  # open the TUI
beagle recap guide                                            # the agent guide
```

It ships inside the `beagle` binary (`brew install beagle-tools/tap/beagle`;
quick start in [`../README.md`](../README.md)). It needs the GitHub CLI,
signed in (`gh auth login`), and uses [`delta`](https://github.com/dandavison/delta)
for the Diff tab when it's on your `PATH`. No `beagle setup` step.

Then ask an agent to "write the recap for <PR>"; it follows
[`docs/AGENT_GUIDE.md`](docs/AGENT_GUIDE.md), printed by `beagle recap guide`.
Or let a job write them for you (next section).

## Recaps written for you

`beagle agent` ships a ready-made recap job. It finds your PRs (whatever
account `gh` is logged in as), writes or refreshes a recap of each, and runs
`beagle recap done` so your phone hears about it. It only writes the recap
store: it never comments on, approves or changes a PR. You need `gh`
signed in and Claude Code (`claude`) on your `PATH`.

```sh
beagle agent examples install recap   # writes ~/.config/agentd/manifests/recap/
beagle agent apply                    # load it (the daemon also picks it up on its own)
beagle agent -j recap                 # your open PRs, and those merged in the last week
beagle agent -j recap -p pr=https://github.com/<owner>/<repo>/pull/<n>   # one PR
```

The job runs under the agentd daemon: start it once with `beagle agent
daemon install` (or `beagle agent daemon run` in a terminal), or the run
sits `pending`. `examples install` checks and tells you which it is
(`beagle agent status` too); watch it with `beagle agent`. A free script step runs
first and stops early, with a notification saying why, when `gh` is logged
out, the store isn't writable by the job, or you have no PRs to recap, so
the model only runs when there is work. To run it on a timer, add a
`schedule:` to `recap.yaml` (for example `schedule: "0 9 * * 1-5"` with
`timezone: local`).

**Where recaps appear.** In the recap store (`beagle recap path`, `~/recaps`
by default): open them with `beagle recap`, or on the Beagle iPhone app
through `beagle serve` (see [`beagle/serve/README.md`](../../beagle/serve/README.md)).

**Make it yours.** The recaps get much better when the agent can read your
docs and the code around a change. Fill in the "Your context" section at the
top of `~/.config/agentd/manifests/recap/prompts/recap-write/00-recap.md`:

- where your architecture docs live, and which page to start from;
- where your code checkouts live, so it can read the files around a diff;
- how a ticket key in a PR title maps to a ticket URL;
- product and service names a newcomer wouldn't know.

Folders outside your home also need an `add_dirs:` entry in
`recap-write.yaml`. The job's own notes are in `jobs/recap/job-purpose.md`
next to it.

**If your store is elsewhere.** The job may only write the store its
`recap-write.yaml` names (`- Edit(~/recaps/**)`). `install` reads
`beagle recap path` and writes your store's line for you; if you move the
store later, the job stops with the exact line to change. The job runs from
`~`, so a store set by `root` in `recap.toml` is what counts; one picked by
`$BEAGLE_RECAP_ROOT` in your shell is not seen by the daemon.

## Commands

- `beagle recap [ID|PR]`: the TUI, on that recap (default: the newest PR)
- `beagle recap new <PR> [--ticket ID] [--ticket-url URL]` /
  `beagle recap refresh <ID|PR> [--ticket-url URL]` (re-pulls metadata and
  diff, keeps the write-up)
- `beagle recap list [--json] [--archived]` / `beagle recap sync`
- `beagle recap done <ID|PR>`: the write-up is finished; tells your phone
  (agents run it after writing `summary.md`)
- `beagle recap show <ID|PR> [--diff]` / `beagle recap path [ID|PR]`
- `beagle recap comments <ID|PR>` / `comments sync` /
  `comments pending [--json]` / `comments review <ID> <THREAD> <FILE>`
- `beagle recap archive <ID|PR>` / `unarchive <ID|PR>` /
  `merge-check <ID|PR>` (read-only: never merges)
- `beagle recap guide`: the agent guide

`beagle recap --help` is the authoritative list.

A PR is a URL or `owner/repo#n`; an ID is the recap's folder name,
`<repo>-<n>` (e.g. `widgets-42`).

## Phone notifications

With `beagle serve` running, the Beagle iPhone app gets a push when one of
your PRs merges or closes (`beagle recap sync` or the TUI's poller notices),
when people leave new comments on it (a comments sync), and when
`beagle recap done` marks a write-up ready. Each is a switch in the app's
Recap settings; `BEAGLE_EVENTS=0` turns them off. The contract is
[`docs/serve-push.md`](../../docs/serve-push.md), section "Recap".

## Where recaps live

In `recaps/` under a store root: `--root DIR`, else `$BEAGLE_RECAP_ROOT`
(or the older `$RECAP_ROOT`), else `root = "…"` in
`~/.config/beagle/recap.toml` (the older `~/.config/recap/config.toml` is
still read while the new file doesn't exist), else the nearest parent
directory that has `recaps/`, else the current directory. A config file that
doesn't parse prints a warning and recap runs on defaults.

The same config file controls what the Comments tab ignores:

```toml
root = "~/notes"

[comments]
ignore_authors = ["dependabot[bot]", "github-actions[bot]"]  # the default
ignore_bots = true                                           # the default
automated_markers = []   # e.g. ["Automated reply"]: hide replies a tool posted as you
```

## Keys

- `j/k` move (the PR list, or a line cursor in the pane) · `enter` focus in
  (list → pane → agent review) · `esc`/`b` back out
- `tab`/`]`, `shift-tab`/`[` or `1`/`2`/`3` Summary / Diff / Comments (and focus the pane)
- `n/N` next / previous file (or thread) · `J/K` `space` `ctrl-d/u` page ·
  `g/G` top / bottom · `h/l` pan sideways
- `v` select lines · `y` copy · `Y` copy the PR URL · `i` copy the recap id
- `o` open the PR · `t` open the ticket
- `D` draft ⇄ ready for review · `M` merge (only when approved, every check
  green and GitHub says it can; auto-merge while checks run) · `X` close
  without merging (and archive). Each asks first.
- `a` archive · `s` show the archive · `U` restore. Merged PRs archive
  themselves 24 hours after merging.
- `w` resize the PR list: ←/→ (h/l) width · `0` default · `Esc` done (not saved)
- `r` reload · `?` help · `q`/`Q` quit

## Develop

```sh
make check-beagle     # from the repo root: fmt, clippy, tests, docs
```

Shared TUI pieces (markdown, wrapping, the scrolling pane, widgets) live in
`utils/tui` (`beagle-tui`).
