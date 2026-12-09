# beagle standup

A terminal UI for **standup reports**: an agent gathers what you did since
the last standup (tracker tickets, PRs, commits), writes it up as plain
files, and `beagle standup` renders it — one big-picture **overview**, then a
short write-up per **ticket** with ASCII diagrams and one-key links to the
ticket and its PRs.

It is a catch-up, not a record: it exists so you get the context back in a
couple of minutes.

```text
 standup  Tuesday 2026-10-27  since 2026-10-24   report 1/2  [ older · ] newer
┌ Items · 3 tickets ──────────┐┌ ABC-123 ────────────────────────────────────────┐
│ ★ Overview                  ││ Gateway returns 502s on pod restart             │
│   the big picture           ││ ● In Review  ·  api-gateway, web-server         │
│ ● ABC-130 In Progress       ││ ticket https://tracker.example.com/…  [o]       │
│   Release prep              ││                                                 │
│▌● ABC-123 In Review         ││ TL;DR                                           │
│   Gateway returns 502s on…  ││ The gateway returned 502s every time a pod…     │
└─────────────────────────────┘└─────────────────────────────────────────────────┘
 j/k move · enter/esc focus · v select · y copy · i id · o ticket · p PRs · d reports · ? help
```

## Use

```sh
beagle standup                 # open the TUI on the newest report (live-reloads)
beagle standup --date 2026-10-27   # or a given day's report
beagle standup guide           # the agent guide: CLI, on-disk format, workflow
```

It ships inside the `beagle` binary (`brew install beagle-tools/tap/beagle`;
quick start in [`../README.md`](../README.md)). No `beagle setup` step, and
standup itself calls no service: the agent gathers tickets and PRs with its
own tools (usually `gh` and your tracker's CLI or MCP).

Ask an agent to write today's standup: it follows the guide
([`docs/AGENT_GUIDE.md`](docs/AGENT_GUIDE.md), printed by
`beagle standup guide`), finds the window (`beagle standup last`), gathers
your tickets and PRs since then, and writes the report while you watch.

```sh
beagle standup new [DATE] [--since DATE] [--title TEXT]
beagle standup ticket ABC-123 --title "…" [--date DATE] --url … --state "In Review" \
  [--system api-gateway]... [--pr URL]... [--update]
                               # --update rewrites ticket.toml (pass every field); keeps summary.md
beagle standup done [DATE]     # mark it written: pushes "your standup is ready"
beagle standup list [--json]   # reports, newest first
beagle standup show [DATE]     # the whole report as one markdown document
beagle standup last            # newest report date
beagle standup path [DATE]     # where it lives
```

`beagle standup done` (default today) is the agent's last step: it checks
the report exists and appends one `ready` record to
`~/.local/state/beagle/events/standup.jsonl`, which `beagle serve` pushes to
the Beagle app on your phone (`../../docs/serve-push.md`, "Standup").
`BEAGLE_EVENTS=0` turns that off.

## Where reports live

In a `standups/` directory under a store root, one folder per date. The root
is `--root DIR`, else `$BEAGLE_STANDUP_ROOT` (or the older `$STANDUP_ROOT`),
else `root = "…"` in `~/.config/beagle/standup.toml` (the older
`~/.config/standup/config.toml` is still read while the new file doesn't
exist), else the nearest parent directory that has `standups/`, else the
current directory. A config file that doesn't parse prints a warning and
standup runs on defaults.

## Keys

`j/k` move (the list, or a line cursor in the write-up) · `enter` open
the write-up · `esc`/`b` back · `J/K` `space` `ctrl-d/u` page · `g/G` top/bottom
· `v` select lines · `y` copy the line/selection (list: the ticket URL) ·
`Y` copy the ticket URL · `i` copy the id (the date, or `<date> <ticket>`) ·
`h/l` pan wide diagrams · `d` pick a report by day · `[`/`]` older/newer
report · `o` open the ticket · `p` open its PRs · `w` resize the list (←/→,
`0` default, `Esc` done) · `r` reload · `?` help ·
`q`/`Q` quit.

## Develop

```sh
make check-beagle     # from the repo root: fmt, clippy, tests, docs
```

Shared TUI pieces (markdown, wrapping, the scrolling pane, widgets) live in
`utils/tui` (`beagle-tui`).
