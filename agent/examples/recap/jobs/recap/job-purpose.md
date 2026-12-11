# recap/recap

Keeps a plain-language **recap** of each of your PRs in the recap store
(`beagle recap path`), shown beside the PR's diff in `beagle recap` and on
the phone: the problem one layer down, why the PR is needed, what the
change does, how to review it, and what's left. It is not a code review:
it never grades, comments on, approves or changes a PR.

## How it starts

- No schedule. Started by hand; add a `schedule:` to `recap.yaml` to run it
  on a timer.
- `beagle agent -j recap -p pr=https://github.com/acme/widgets/pull/42`:
  recap one PR (create it, or refresh it if it exists). `acme/widgets#42`
  works too.
- `beagle agent -j recap`: sweep every open or draft PR of yours (whatever
  account `gh` is logged in as) and those merged in the last 7 days; create
  missing recaps, refresh stale ones.

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `recap` (gate) | script `scripts/recap-gate.sh`, 3m | `pr` param; `beagle recap path`; `gh auth status`; `gh search prs --author @me`; `recap-write.yaml`'s `Edit(...)` rules | `sources.md` (store, date, scope); `notify.txt` when it stops | `recap-write`, passing `pr` when given (not when the sweep finds no PRs) |
| `recap-write` | claude, 25m, one at a time | `beagle recap guide/list/show/comments`; `gh search prs`, `gh pr view/diff/checks`, `gh run view`; the docs and code named in the prompt's "Your context" | `<store>/<repo>-<n>/` (`summary.md` with the eight headings, `diagrams/`) via `beagle recap new/refresh` and file edits; `beagle recap done`; `notify.txt` | — |

## Where things live

- Manifests: `recap.yaml`, `recap-write.yaml`; gate `scripts/recap-gate.sh`;
  prompt `prompts/recap-write/00-recap.md` (its "Your context" section is
  yours to fill in).
- The store: whatever `beagle recap path` prints from `~` (default
  `~/recaps`; set `root` in `~/.config/beagle/recap.toml` to move it).
  `beagle recap guide` is the format's source of truth.
- Run data: `~/.local/state/agentd/data/<run-id>/` (`sources.md`,
  `notify.txt`).

## Known failure modes

- `pr must be a PR URL or owner/repo#n` → a bad param; fix the caller.
  **Auto-fixable** when a triggering step passes the wrong shape.
- `beagle is not on PATH` / `gh is not installed` / `gh is not logged in`
  → **Human-only**: install beagle or gh, or run `gh auth login`.
- `the writer may not edit the recap store …` → the store moved (a `root`
  in recap.toml) but `recap-write.yaml` still allows the old one.
  **Auto-fixable**: add the `Edit(...)` line the message names.
- A permission refusal in the writer (`cd`, a pipe, `$(...)`, `gh api`) →
  **Auto-fixable**: the prompt's headless rules or `allowed_tools`.
- The writer times out on a big sweep → it does newest first and lists the
  rest as skipped; run the job again.

## Rules a repair must keep

- Read-only on GitHub: never comment, approve, edit, merge or push. No
  `gh api`.
- Write only inside the recap store and the run's data dir.
- Never write secrets, tokens, account ids, internal hostnames or customer
  data into a recap.
- Never hand-write `recap.toml` or `diff.patch`.

## Verify a fix

- `sh -n scripts/recap-gate.sh`; `cargo test -p agent-core --test recap_example`.
- `beagle agent -j recap -p pr=<one of your PRs>`, then
  `beagle recap show <id>`.
