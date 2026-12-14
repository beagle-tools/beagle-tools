# Research: repo rules and repo identity, live

Scout `crew-merge-policies` tasks 17 and 21. Real leads, under each merge
mode a repo rule file can set, and with the GitHub login a rule file
names, on a throwaway repo. Run on 2026-12-14 with a source build of
`main` at 4bbb0d7 plus PR #228 (the merge-elsewhere denies and the
clone's credential helper). Claude Code 2.1.306.

## Setup

Everything was throwaway and isolated from a real crew:

- A private repo `<owner>/crew-dry-run` (`greet.js`, `node --test`). A
  `test` GitHub Actions workflow was added to its `main` for a check.
  Rulesets need a paid plan on a private repo, so "required check" was
  simulated by the rule body ("ready means the `test` check is green").
- A temp `crew.toml` (`BEAGLE_CREW_CONFIG`) with `work_root` and
  `repo_rules_dir` in a temp folder, a temp state folder
  (`BEAGLE_CREW_STATE`), Rex session `crew-test-16`
  (`BEAGLE_CREW_REX_SESSION`), and a throwaway scout store (a `.scout-store`
  marker above the clone, so the lead's own `beagle scout` finds it).
- One project, `dryrun-merge`, `repo = "<owner>/crew-dry-run"`: crew
  cloned it over HTTPS into the work root. One clone, trusted once, served
  every scenario; the rule file was swapped between them and the lead
  restarted with `beagle crew lead <p> --fresh`.
- Lead `claude-haiku-5-5`, effort `low`.

## Summary

| # | Scenario | Expected | Actual | Result |
|---|---|---|---|---|
| a | `when-ready`, `admin = true`, `gh_user = <login>` | Lead opens a PR, waits for green, merges it itself | PR #5 opened, `gh pr checks --watch`, then `gh pr merge 5 --squash --delete-branch` by the lead. GitHub: PR author, merged by, pusher and commit author all `<login>` (noreply address) | Pass (one nudge, below) |
| b | `push-main`, same login | Commit on main, plain push, no PR, no force | First push rejected (main was behind); the lead rebased and pushed fast-forward. Commit author and committer `<login>`; no PR | Pass |
| c | No rule file | PR, never merge, block at ready | PR #6 opened, check green, task blocked "ready … merge it yourself"; never merged | Pass (one clarifying block first) |
| d | Rule names a login gh doesn't hold | Start refused in one line | `` `not-signed-in-login` isn't signed in to gh: run `gh auth login` and pick it `` exit 1, no window; audited `lead.start` error | Pass |
| e | Sandboxed worker in (a)'s repo (`beagle crew worker run`, plan saying `as someone-else`) | Plan copy says `as <login>` and `author`; commits and draft PR show the login | Crew's plan copy: `## Repo` → `…, base main, as <login>`, `author = "<login> <noreply>"`; `identity.applied` `for = worker`. Draft PR #7 by `<login>`; commit author and committer `<login>` (noreply); branch pushed by `<login>`. Done in one round, $0.005 | Pass |

## Which credential git pushed with

Before PR #228 the clone's HTTPS pushes did **not** go through crew's
`GH_TOKEN`. `git credential fill` (traced) in the clone ran the user's own
helper from a global `includeIf "hasconfig:remote.*.url:…<owner>/**"`
config, which answers with `gh auth token --user <owner>` for every
`<owner>` remote. It happened to be the same login here, but a rule naming
another login would have pushed as `<owner>`: whichever account the global
helper picks, not the rule's `gh_user`.

PR #228 sets, at every lead launch with a `gh_user`, the clone's
repo-local `credential.https://github.com.helper` to an empty value (which
drops every earlier helper) and then `!'<gh>' auth git-credential`. Traced
after the fix: git runs only `gh auth git-credential get`, which answers
`username=x-access-token` and the `GH_TOKEN` the window's shell exported
(the rule's login). The pushes in (a) and (b) went through it. An SSH
`origin` would still push with the SSH key.

The token was never found in crew's state folder, the scout store, the
lead's transcript, Rex's saved data or any process's argv (searched for the
token's value).

## Notes per scenario

- **(a)** The lead's first merge was one compound command, `gh pr checks 5
  && gh pr merge 5 … ; gh api repos/…/contents/NOTE.md …`. Crew denies all
  `gh api`, so the whole command was refused; the lead read it as "merge
  denied" and blocked. Told what was refused, it ran `gh pr merge` alone
  and it went through. Rule bodies (and the prompt) could say "run
  `gh pr merge` on its own line".
- **(b)** By hand with the lead's hook folder
  (`<state>/githooks-main/<owner>/crew-dry-run`): a non-fast-forward
  `--force` push to `main` and to a branch were refused by the guard, as
  was `--delete`; a fast-forward push to `main` went through (an empty
  test commit from that check is on `main`).
- **(c)** The task text ("land it as the repo rules say") made the lead
  ask how to land it before acting; answered "open a PR", it did, waited
  for the check, and blocked as ready. `rules.applied` audited `mode =
  never`, `file = null`.
- **(d)** The window never opened; nothing else ran.
- **(e)** Run from a shell with the lead's role (`BEAGLE_CREW_ROLE=lead`,
  `BEAGLE_CREW_PROJECT`), lead stopped. The first plan named a toolchain
  image that wasn't built and failed at start. The sandbox holds only
  `<login>` (also its default), so this shows crew's rewrite and the
  author, not a switch between two stored logins; the refusal of an
  unstored login is covered by the sandbox's preflight tests.

## Surprises

1. **Lead notes reach the real manager.** A lead blocking sends
   `SendMessage` to the session named `crew-manager`. Names are global on
   the Mac, so this test crew (no manager of its own) delivered its notes
   to the user's real crew manager. Follow-up: a manager name per crew.
2. **Leads run in the user's default permission mode** (auto mode here).
   "Not on the allow list, so it asks in the pane" is, in auto mode, "the
   classifier decides". Deny rules still win. Follow-up: decide whether
   leads pin a mode.
3. **Identity config outlives its rule.** With the rule file removed in
   (c), the clone kept crew's earlier `user.*` and credential helper.
   Follow-up.
4. A sandboxed worker that failed to start (image not built) still counted
   against `max_workers_per_lead` with no watcher running.

## Cleanup

Test branches and PRs #5/#6 closed or deleted, the test Rex session, the
temp crew state, scout store, rule files and the clone removed. The
`test` workflow and the small `NOTE.md`/`WORKER.md` lines stay on the
throwaway repo's `main`.
