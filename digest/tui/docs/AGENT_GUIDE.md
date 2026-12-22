# beagle digest — agent guide

How a job writes a daily digest, and how to read one back. The binary
carries this file: run `beagle digest guide` from anywhere to print it.
Read it once; after that the **Quick reference** is enough.

---

## 1. What this is

`beagle digest` is a CLI and terminal UI for **digests**: one titled doc
per day, organized like a standup.

- A **collection** belongs to one job (`acme`). It holds one **digest per
  day** (`2026-12-22`).
- A digest is a **title**, an **overview**, then **sections**. Each
  section has a title, an optional **tag** (a stage or status, such as
  `proposal` or `blocked`), an optional **link**, and a markdown body.
- **Jobs write the files** through the CLI. **A person reads them** in the
  TUI (`beagle digest`), which reloads live while a job writes.

```text
 job ──writes──▶ <root>/acme/2026-12-22/…  ◀──watches── TUI ──▶ reader
  ▲                                                       │ o → link
  └──── beagle digest show / list --json (read back) ─────┘
```

---

## 2. Quick reference

```sh
beagle digest guide                                  # this document
beagle digest new <COLLECTION> --title TEXT [--date D] [--body FILE|-]
beagle digest section <COLLECTION> <ID> --title TEXT [--tag TAG] [--link URL]
                      [--date D] [--body FILE|-]
beagle digest show <COLLECTION> [DATE]               # a digest as markdown (default newest)
beagle digest list [COLLECTION] [--json]             # collections, or one's digests
beagle digest path [COLLECTION] [DATE]               # store root / collection / digest dir
beagle digest                                        # the TUI
```

- `D`/`DATE` is `YYYY-MM-DD`; it defaults to today (local time) when
  writing. `--root DIR` works on every command.
- `COLLECTION` and `ID` are lowercase names: `a-z`, `0-9`, `-`, `_`, `.`
  (not first), up to 64 characters.
- `--body -` reads the body from stdin; `--body FILE` from a file.
- Commands that write print only the path they wrote, so
  `$(beagle digest section …)` gives you the file.
- Exit codes: `0` ok, `1` runtime error, `2` bad arguments.

---

## 3. Writing a day's digest

Every command is safe to re-run: it creates what is missing and updates
what you pass, never duplicating anything.

```sh
# 1. The day's digest, with a clear title (required) and its overview.
beagle digest new acme --title "Pipeline review: 2 new, 1 moving" --body - <<'MD'
Two new opportunities came in; Initech moved to proposal.
MD

# 2. One section per item. --tag is its stage or status; --link is what
#    `o` opens in the TUI.
beagle digest section acme globex --title "Globex" --tag discovery \
  --link https://example.com/globex --body - <<'MD'
**Where it stands.** First call done; they want a pilot.

**Next.** Send the pilot plan by Friday.
MD

beagle digest section acme initech --title "Initech" --tag proposal --body - <<'MD'
Proposal sent on Monday; waiting on legal.
MD
```

- **Title every digest.** The TUI lists days by their titles and shows
  `(untitled)` in red for a digest without one. A `section` on a day with
  no digest yet creates it untitled, so run `new` first (or after: it
  retitles).
- Re-running `section` with a new `--title`/`--tag`/`--link` rewrites the
  header and **keeps the body**, unless you pass `--body`.
- Sections show in id order. For a fixed order, number the ids:
  `01-globex`, `02-initech`.
- Write the overview for a reader who has two minutes: what changed today
  and what needs attention. Keep each section short.

---

## 4. On disk

The **store root** is, first match wins:

1. `--root DIR`
2. `$BEAGLE_DIGEST_ROOT`
3. `root = "…"` in `~/.config/beagle/digest.toml` (a broken file warns
   and is skipped)
4. `$XDG_DATA_HOME/beagle/digest` (so `~/.local/share/beagle/digest`)

```text
<root>/
  acme/                      a collection (one per job)
    2026-12-22/              one digest per day
      overview.md            +++ title, created +++ then the overview
      sections/
        globex.md            +++ title, tag, link +++ then the body
        initech.md
```

Each file is markdown with a TOML header between `+++` lines:

```text
+++
title = "Globex"
tag = "discovery"
link = "https://example.com/globex"
+++

**Where it stands.** First call done; they want a pilot.
```

You may edit these files directly — keep the header intact. A file
without a header is all body (its id becomes the title); a header that
doesn't parse shows the whole file and a warning, never an error.
Files over 2 MiB are skipped with a warning.

---

## 5. Reading it back

- `beagle digest show acme` prints the newest digest as one markdown
  document; `beagle digest show acme 2026-12-21` an older one.
- `beagle digest list --json` lists collections (`name`, `digests`,
  `latest`); `beagle digest list acme --json` lists that collection's
  digests, newest first (`collection`, `date`, `title`, `sections`).

## 6. The TUI

`beagle digest` opens on the collections. `Enter` goes in (collection →
its days → the digest → the content pane), `Esc`/`b` back out. `[`/`]`
move to the older/newer day, `o` opens the selected section's link, `y`
copies (the line in the content pane, else the link), `Y` the link, `i`
the id (`acme 2026-12-22 globex`), `r` reloads, `w` resizes the list, `?`
shows every key, `q` quits.
