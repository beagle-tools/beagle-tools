# beagle digest

A terminal UI and CLI for **daily digests**. Any agent job can write one:
each job has a **collection** (`acme`), and each collection holds **one
digest per day**, organized like a standup — a clear **title**, a short
**overview**, then **sections**, each with a title, an optional **tag**
(a stage or status), an optional **link** and a markdown write-up.

```text
 digest  acme  Tuesday 2026-12-22   digest 1/2  ·  [ Mon 12-21  ] —
┌ 2026-12-22 · 2 sections ───┐┌ globex ───────────────────────────────────────┐
│ ★ Overview                 ││ [discovery] Globex                            │
│   the big picture          ││ link  https://example.com/globex  [o]         │
│▌[discovery] globex         ││                                               │
│   Globex                   ││ Where it stands. First call done; they want…  │
│ [proposal] initech         ││                                               │
│   Initech                  ││                                               │
└────────────────────────────┘└───────────────────────────────────────────────┘
 j/k move · enter open · esc back · [ ] older/newer · o link · y copy · i id · ? help
```

## Use

```sh
beagle digest                  # the TUI: collections → days → digest (live-reloads)
beagle digest guide            # the agent guide: CLI, on-disk format, workflow
```

A job writes a day's digest with:

```sh
beagle digest new acme --title "Pipeline review: 2 new, 1 moving" --body - <<<"Overview…"
beagle digest section acme globex --title "Globex" --tag discovery \
  --link https://example.com/globex --body - <<<"Where it stands…"
beagle digest section acme initech --title "Initech" --tag proposal --body notes.md
```

```sh
beagle digest new <COLLECTION> --title TEXT [--date D] [--body FILE|-]
beagle digest section <COLLECTION> <ID> --title TEXT [--tag TAG] [--link URL] [--date D] [--body FILE|-]
beagle digest show <COLLECTION> [DATE]     # a whole digest as markdown (default: newest)
beagle digest list [COLLECTION] [--json]   # collections, or one collection's digests
beagle digest path [COLLECTION] [DATE]     # where it lives
```

Every write is safe to re-run: `new` retitles an existing digest (and
replaces its overview with `--body`); `section` rewrites the header and
keeps the body unless `--body` is given. `--title` is required on `new`
so every digest has a clear title; a digest without one shows
`(untitled)` in red. It ships inside the `beagle` binary; no setup step.

## Where digests live

```text
<root>/acme/2026-12-22/overview.md          +++ title, created +++ then the overview
<root>/acme/2026-12-22/sections/globex.md   +++ title, tag, link +++ then the body
```

The root is `--root DIR`, else `$BEAGLE_DIGEST_ROOT`, else `root = "…"`
in `~/.config/beagle/digest.toml`, else `~/.local/share/beagle/digest`
(`$XDG_DATA_HOME` honoured). Sections show in id order (`01-globex`,
`02-initech` for a fixed order).

## Keys

`j/k` move · `enter` open (collection → days → digest → content) ·
`esc`/`b` back · `J/K` `space` `ctrl-d/u` page · `g/G` top/bottom ·
`[`/`]` older/newer day · `v` select lines · `y` copy the line/selection
(list: the link) · `Y` copy the link · `i` copy the id
(`acme 2026-12-22 globex`) · `o` open the section's link · `h/l` pan ·
`w` resize the list (←/→, `0` default, `Esc` done) · `r` reload · `?`
help · `q`/`Q` quit.

## Develop

```sh
make check-beagle     # from the repo root: fmt, clippy, tests, docs
```

Shared TUI pieces (markdown, wrapping, the scrolling pane, help and
footer) live in `utils/tui` (`beagle-tui`).
