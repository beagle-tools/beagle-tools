# Skills

The single source of truth for every coding-agent skill in this repo. Each
skill is `skills/<name>/SKILL.md` with `name` / `description` frontmatter.
`.claude/skills/<name>` are symlinks here, so Claude Code finds them when
working inside this checkout; rca embeds `beagle`, `beagle-review` and
`beagle-review-pr` from these files (`rca/tui/src/skill.rs`), so they ship inside
the `beagle` command and `beagle rca skill install` (and `beagle setup`)
installs them. `crew` is embedded the same way by `beagle crew`
(`crew/tui/src/skill.rs`); `beagle crew skill install` (and `beagle setup`'s
`crew-skills` step) copies it to `~/.claude/skills/crew`, replacing a
symlink there with the copy.

| Skill                                                     | What it does                                                                                                                      |
| --------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| [`beagle`](beagle/SKILL.md)                               | Create and maintain RCA workspaces rendered live by the Beagle TUI and desktop app.                                               |
| [`beagle-review`](beagle-review/SKILL.md)                 | Load an RCA by id (`beagle rca context <id>`) and answer questions about it, read-only.                                           |
| [`beagle-review-pr`](beagle-review-pr/SKILL.md)                         | Hand one PR (URL or `owner/repo#n`) to `beagle agent`'s `pr-review/pr-review` job, print the run id and where to follow it; never reviews it itself. |
| [`beagle-create-issue`](beagle-create-issue/SKILL.md)     | Turn a feature description into one-PR-sized, agent-ready GitHub issues with exact code paths, tests and release labels.          |
| [`beagle-complete-issue`](beagle-complete-issue/SKILL.md) | Take an issue to a merged PR: branch, implement, test, open the PR, wait for the `gate`, squash-merge, watch the per-app release. |
| [`crew`](crew/SKILL.md)                                   | Make this chat the `beagle crew` manager: status from `beagle crew --json`, requests to leads in the user's own words, approvals in the lead's window, `start`/`lead`/`stop`; never approves or merges. |
| [`crew-status`](crew-status/SKILL.md) | A read-only update on every `beagle crew` lead: a table of progress, current task, state and last activity, what waits on you, open PRs, problems and next steps. |
| [`sandbox-plan`](sandbox-plan/SKILL.md)                   | Interview briefly, write a `beagle sandbox` plan with `plan new`, fill every section, `plan check` until it passes; prints the `run` command, never runs it. |

The issue → PR → release flow these drive is in
[`docs/SDLC.md`](../docs/SDLC.md).

**Not here:** scout's own skills, `scout` and `scout-build`, live with the
crate that embeds them, in
[`scout/tui/skills/`](../scout/tui/skills/), and install with
`beagle scout skill install`. `scripts/skills/install.sh`
only installs the skills in this directory.

## Install

```sh
scripts/skills/install.sh                    # all skills, Claude Code + Codex
scripts/skills/install.sh --agent claude     # only Claude Code
scripts/skills/install.sh beagle-create-issue beagle-complete-issue
scripts/skills/install.sh --copy             # Claude: snapshot instead of symlink
scripts/skills/install.sh --dry-run          # show what would change
scripts/skills/install.sh --uninstall        # remove what it installed
```

| Agent       | Installed at                 | How                                                      |
| ----------- | ---------------------------- | -------------------------------------------------------- |
| Claude Code | `~/.claude/skills/<name>/`   | symlink to `skills/<name>/` (`--copy` to snapshot)       |
| Codex       | `~/.codex/prompts/<name>.md` | copy of `skills/<name>/SKILL.md` without its frontmatter |

- The paths match `rca/tui/src/skill.rs`, so `beagle rca skill install` and
  this script agree on where a skill lives.
- Claude symlinks track your checkout: `git pull` updates the skills. Use
  `--copy` if the checkout may move or be deleted.
- Codex is always a copy (re-run the script after pulling). Codex injects
  prompts verbatim, so the frontmatter is dropped — exactly what
  `beagle rca skill install` writes. A symlink there would let it, since it
  writes through links, overwrite the repo's `SKILL.md`.
- Re-running is safe. The script never replaces or removes a file or
  directory it didn't install (or that you've edited); `--force` does.
- `beagle setup` (step `crew-skills`) and `beagle update` replace a
  `crew` symlink with a copy of the binary's skill. Re-run this script
  after them if you want the link back.
- Caveat: with Claude symlinks, the standalone rca binary's `beagle update`
  sees `beagle`/`beagle-review`
  as outdated whenever your checkout differs from the binary's snapshot, and
  accepting its refresh writes the snapshot into your checkout. Decline it,
  or use `--copy`.

## Adding a skill

1. Create `skills/<name>/SKILL.md` with `name` and `description` frontmatter
   (the description says what it does and when to trigger it).
2. Keep it under 400 lines; put long reference material in sibling files.
3. If it should be discoverable inside this repo, add
   `ln -s ../../skills/<name> .claude/skills/<name>`.
4. Add a row to the table above.
