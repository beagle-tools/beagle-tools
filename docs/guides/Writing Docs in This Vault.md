---
title: Writing Docs in This Vault
tags: [guides, docs, conventions]
created: 2026-12-17
updated: 2026-12-17
---

# Writing Docs in This Vault

The `docs/` folder is an [Obsidian](https://obsidian.md) vault: plain
Markdown notes joined by `[[wikilinks]]` into a graph. Anyone can read it
on GitHub or in a text editor; Obsidian adds the graph view and link
navigation. This note is the style guide for everyone who adds or edits a
note, human or agent.

Part of [[Guides]]. Back to [[Home]].

## Who you are writing for

Readers are people and AI agents **arriving cold**. Assume they know
nothing about this repo. Start each note with what the thing is and why it
exists, then narrow down to how it works.

## How the vault is organized

```text
 docs/
   Home.md                  the vault's front page
   devops/DevOps.md         hub ─▶ notes about CI, releases, tap, signing
   architecture/Architecture.md  hub ─▶ the binary, crates, serve, storage
   tools/Tools.md           hub ─▶ one note per tool
   guides/Guides.md         hub ─▶ contributor guides (this area)
   CODING_STANDARDS.md, TESTING.md, ...   the long-form docs (stay put)
```

Each area has **one hub note** named for the area. The hub links every note
in its area with a one-line description. Every note links back to its hub
and to `[[Home]]`.

## The rules

### Frontmatter

Every note starts with:

```yaml
---
title: Human-readable title
tags: [area, subarea]
created: 2026-12-17
updated: 2026-12-17
---
```

Bump `updated` when you change a note.

### File names

The file name is the label in the graph, so it must read well alone: Title
Case with spaces, like `docs/devops/Release Pipeline.md`. Never name a note
`README`, `index`, `_index`, `misc`, `notes` or `untitled`.

**One exception:** tool notes in `docs/tools/` keep the lowercase name of
their subcommand (`agent.md`, `crew.md`, `scout.md`, …), and the
`server-mode` note does too, so `[[scout]]` reads exactly like
`beagle scout`. Links are case-sensitive, so write them lowercase.

New notes can start from the skeleton in `docs/_templates/note.md`.

### Size and scope

- **One concept per note.** If a note explains two things, split it.
- Prefer more, shorter notes: aim for 60–250 lines.
- **Hard maximum: 400 lines**, the same limit the code has.

### Links

- Link liberally with `[[Note Name]]`, by note name, not path. Section and
  alias forms work too: `[[CI Pipeline#Change detection|change detection]]`.
- Link to related notes in **other areas** as well as your own.
- Linking to a note that doesn't exist yet is fine; it shows as a stub in
  the graph until someone writes it.
- Link to the existing long-form docs by name: `[[CODING_STANDARDS]]`,
  `[[TESTING]]`, `[[SDLC]]`, `[[LAYOUT]]`, `[[RELEASING]]`,
  `[[DEVELOPMENT]]`, `[[GETTING_STARTED]]`, `[[POWER_USER]]`,
  `[[serve-api]]`, `[[serve-push]]`, `[[multi-mac]]`.

### Durable, not volatile

Write what stays true: architecture, concepts, the *why*, the flow.
Point at the source file for what changes often.

| Write in the note | Point at the source instead |
|---|---|
| Why a job exists, what it decides | Exact versions and pinned SHAs |
| The order of steps in a flow | Long command lists and full flag sets |
| Which file holds a rule | Full config files |
| A short illustrative command | Numbers that get tuned |

Name sources as repo-relative paths in backticks, like
`.github/workflows/release.yml`.

### Don't duplicate the long-form docs

`docs/CODING_STANDARDS.md`, `docs/TESTING.md` and the others stay where
they are. A vault note summarizes their shape and links to them for
detail. If the two ever disagree, fix the long-form doc or flag it.

### Truth

Everything must be **true to the code on `origin/main`**. Read the code,
workflows and scripts; don't guess. When you can't confirm something, say
so in place:

```markdown
> ⚠️ NEEDS VERIFICATION: what you couldn't confirm, and why.
```

### Public-safe

The repo is public and neutral:

- No employer, client or private org/repo names, internal hosts, ticket
  keys or emails. Use `acme/widgets`, `ABC-123`, `tracker.example.com`.
  The affiliation guard scans docs too ([[Coding Standards Overview]]).
- No personal information, and no real usernames except where the code
  itself names the repo owner.
- No secrets, IDs, team IDs, hostnames or tailnet names. Describe a secret
  by **name and purpose only** ("the tap deploy key secret"), never its
  value.

### Style

- Plain, short sentences.
- Tables for comparisons.
- Code spans for paths and commands.
- A small ASCII diagram for any flow with more than two hops.

## Checking your note

Docs in `docs/` are a docs-only change: CI runs only `standards` and
`gate` for them ([[Change Detection]]). Run `make standards` before you
push; it runs the affiliation guard over your new files. Then follow the
normal [[Pull Request Flow]] with a `docs:` commit.

## Related

- [[Glossary]] — add new terms there and link them.
- [[Agent Onboarding]] — the repo-wide rules these build on.
