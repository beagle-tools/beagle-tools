# sandbox

> **Status: in progress.** Only the plan file is built so far
> (`plan new`, `plan check`). Running a plan comes in later tasks.

`beagle sandbox run plan.md` will start a Claude agent inside a small,
locked Linux container and leave it working on one plan until the plan's
"done when" holds: read-only cloud access, a GitHub identity that can only
push sandbox branches and open draft PRs, and a network whose only exit is
a proxy you can watch. Anything it must not do stops it cleanly with a
checkpoint you can resume from.

sandbox ships inside the one `beagle` binary; it has no release of its own.

## Use

```sh
beagle sandbox plan new fix-retry          # writes fix-retry.md, the template
$EDITOR fix-retry.md                       # replace every <example> line
beagle sandbox plan check fix-retry.md     # lists what's missing; exit 0 when ready
```

A plan is Markdown: TOML frontmatter (`title`) between `+++` lines, then
these `##` sections, each filled in:

| Section | Holds |
|---|---|
| `## Goal` | One paragraph: what should exist when this is done |
| `## Repo` | `owner/name` and the base branch (`acme/widgets, base main`) |
| `## Context` | What the agent needs to know first: files, docs, prior PRs |
| `## Done when` | A checklist; each item a command the runner can run or a statement to verify |
| `## May` | Extra allowed actions within the categories |
| `## May not` | Extra limits on top of the forbidden list |
| `## Stop when` | Plan-specific stop conditions (each ends the run as `agent_blocked`) |
| `## PRs` | The stack, one line per PR: `01-slug: what it holds`, numbered in order |
| `## Network` | Extra hosts to allow beyond the defaults |
| `## Budget` | Wall clock, iterations, spend in USD, memory, CPUs |

`plan check` fails on a missing, empty or duplicate section, an unknown
`##` heading, any `<placeholder>` left from the template (use backticks for
a literal `<id>`), a Repo without `owner/name` and `base <branch>`, a Done
when without a checklist item, and a PRs line that isn't `NN-slug: …` in
order.

A filled plan: [`examples/plan.md`](examples/plan.md). The whole design
(containers, network, identities, stop reasons, checkpoints):
[`docs/design.md`](docs/design.md).

## Layout

```text
tui/            the beagle-sandbox crate (lib `sandbox`), CLI only
  src/lib.rs    ABOUT, run, help; plan new / plan check
  src/cli.rs    arguments → Command (pure)
  src/plan/     the template (mod.rs), splitting (parse.rs), check.rs, tests
docs/design.md  the design and threat model
examples/       a filled plan
```
