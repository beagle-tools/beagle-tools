# Running the sandbox as your own GitHub login

The default identity is a GitHub App ([`github-setup.md`](github-setup.md)):
a bot that can only touch the repos you install it on. **User mode** is the
other option: the sandbox's `git` and `gh` run as your own personal GitHub
login, so commits and draft PRs show as you. It takes one command and no
App, at a cost: the token is your login's token, so it can reach every repo
that login can. Only the policy hook (below) and the repo's rulesets stand
between the agent and that reach.

You can store several logins (say a personal one and one for another
org's repos); a plan runs as the one its repo maps to, or the one it
names. If `gh` on your Mac
holds several accounts, the sandbox never uses the *active* one: it uses
only a login you stored here and the plan picked, and refuses a token that
GitHub says belongs to anyone else.

## 1. Sign that login in to gh

```sh
gh auth login                       # once; adds <your-login> next to any other accounts
gh auth status                      # <your-login> should be listed (active or not)
```

Don't `gh auth switch`: the sandbox doesn't care which account is active.

## 2. Store the logins runs may use

```sh
beagle sandbox auth set-github-user <your-login>
#  stored GitHub login <your-login> (beagle-sandbox.github.v2): sandbox commits
#  and PRs as it will be by <Your Name> <<id>+<your-login>@users.noreply.github.com>
#  logins: <your-login> (default)

beagle sandbox auth set-github-user <other-login>          # add another
beagle sandbox auth set-github-user <other-login> --default # make it the default
beagle sandbox auth set-github-user --remove <other-login> # drop one
beagle sandbox auth set-github-user --clear                # drop all: back to the App
```

Each add checks before storing: `gh auth token --user <login>` must give a
token, and `gh api user` with that token must answer `<login>`. Only the
logins are stored (Keychain, service `beagle-sandbox.github.v2`, account
`user-logins`, one per line, the default marked `* `), never a token. The
first login you add is the default; `--default` moves it. Removing the
default leaves the one remaining login as the default, or no default when
more remain.

A login stored before the list existed (account `user-login`) still works:
it reads as a list of one, the default, and the next `set-github-user`
change writes the list and deletes the old item.

Stored logins win over the App. `beagle sandbox auth status` and
`beagle sandbox doctor` list them and mark the default.

## 3. Pick the login: by repo, or in the plan

The usual way is to say once which account each org (or repo) uses, in
your own mapping file, `~/.config/beagle/github.toml`
(`$XDG_CONFIG_HOME/beagle/github.toml`). agentd reads the same file
([`agent/docs/configuration.md`](../../agent/docs/configuration.md)), so a
repo gets the same account everywhere:

```toml
default = "octocat"            # optional: when no org or repo matches

[orgs]                         # owner → account, for every repo of that owner
acme = "acme-bot"

[repos]                        # owner/repo → account; beats its org
"acme/widgets" = "octocat"
```

Owners and repos match case-insensitively. A plan can still name its
login at the end of `## Repo`, which wins over the file:

```markdown
## Repo

<owner>/<repo>, base main, as <other-login>
```

What a run uses, first match wins:

1. the plan's `as <login>`;
2. on a resume, the login the first attempt used (kept in the run's
   `run.toml`), so changing the file never moves a run mid-way;
3. the file's `[repos]` entry for the plan's repo;
4. its `[orgs]` entry for the repo's owner;
5. its `default`;
6. nothing: the stored default login, as without a file.

`beagle sandbox plan check` prints the login and why
(`github: runs as acme-bot (github.toml [orgs] entry for acme/widgets)`),
and warns when a run would stop. `auth status` and `doctor` show the file,
the accounts it names, and any that isn't a stored login. A file that
doesn't parse is an error naming the file and line, never a silent
fallback to the default.

`plan check` refuses an `as` with no login after it, something that isn't
a login, or more than one `as`, so a typo never falls back to the default.
At start (and on resume) the run refuses, as `blocked_auth`, a login named
or mapped that isn't on the stored list (whether or not the plan opens
PRs, in one line: "`<login>` has no stored credentials in the sandbox
(…): run `beagle sandbox auth set-github-user <login>`"; a mapped one
also says which entry picked it), and a plan that resolves to none when
there is no default. Nothing is guessed. `beagle crew worker run` writes
the lead's repo login here for you (`crew/README.md`, repo rules).

## 4. Protect the default branch anyway

Keep the `protect-main` ruleset from
[`github-setup.md` step 5](github-setup.md#5-protect-main-on-every-target-repo)
on every repo a plan names, with an **empty bypass list**: rulesets bind
repo admins too, so even your own token can't push to `main` or merge
without a review. That is the hard limit; the hook is the fast one.

## 5. Check it

```sh
beagle sandbox auth check-github <your-login>/<repo>
#  github: as user <your-login> (gh's token for that login; not limited to <your-login>/<repo>: …)
#  github: commits by <Your Name> <<id>+<your-login>@users.noreply.github.com>

# Must FAIL (the ruleset), from an HTTPS clone of the repo:
cd <repo>
beagle sandbox auth check-github <your-login>/<repo> -- git push origin HEAD:main

# Another stored login instead of the default:
beagle sandbox auth check-github <owner>/<repo> --as <other-login>
```

With a command, `check-github` first checks that the current folder's
`origin` push URL is `https://github.com/<your-login>/<repo>` (with or
without `.git`) and refuses without running anything otherwise. Your token
reaches every repo you can push to, so from a checkout of another repo the
same command would push there.

## What a run does with it

The run picks its login once, from the plan, the mapping and the stored
list, as above, and logs it with the reason
(`github: as user acme-bot (github.toml [orgs] entry for acme/widgets; …)`).
Before the clone and before every round, the runner (on your Mac, as you)
checks that login is still on the list (so `--remove` stops the runs using
it at their next round), then runs
`gh auth token --hostname github.com --user <login>` with
`GH_TOKEN`, `GITHUB_TOKEN` and `GH_HOST` cleared, so no other token can
leak in, and checks the answer with `gh api user` whenever the token
changes. A missing token or a token for a different account stops the run
as `blocked_auth` before anything is pushed.

The container gets the same variables as with the App: `GH_TOKEN`, git's
env-only credential helper (`GIT_CONFIG_*`), and `GIT_AUTHOR_*` /
`GIT_COMMITTER_*` set to your profile name and your profile's public
email, or your GitHub noreply address `<id>+<login>@users.noreply.github.com`
when it shows none, looked up at run time. A plan's frontmatter
`author = "Name <email>"` replaces both. The
token is in no file.

## What the hook blocks

The command policy (`sandbox/lib/policy`, rows in `tests/table.rs` and
`tests/as_user.rs`) ends the run (`critical_command`) on:

- pushes to the default branch or anywhere outside `sandbox/<id>/…` and
  the stack branches the plan names (`branch_prefix`, `-> branch`),
  forced pushes (`--force-with-lease` only on this sandbox's own branches,
  for restacking), deleting remote branches (`:branch`, `--delete`),
  `--all`/`--mirror`/`--tags`;
- pushes to any remote but `origin`, or to a URL (`git push <url>`,
  `--repo=`), and `git remote add/set-url/rename/remove`;
- `gh pr merge`, `gh pr ready`, `gh pr create` without `--draft`,
  `gh pr review/close`, `gh repo edit/delete/create/fork`, `gh secret`,
  `gh release`, `gh workflow run`, and anything else `gh` that isn't a read,
  a draft PR, a PR edit or a PR comment;
- `gh pr create/edit/comment` naming another repo (`-R`/`--repo`, or a
  `github.com/<owner>/<name>/…` URL): only the plan's `## Repo` may change;
- `gh auth` anything but `status`, and `gh auth status --show-token`;
- `gh api` with a non-GET method, with fields (an implicit POST), or a
  GraphQL mutation;
- reading the token: `$GH_TOKEN` / `$GITHUB_TOKEN` in a command,
  `printenv GH_TOKEN`, `/proc/*/environ`, `git credential fill`.

Printing the whole environment (`env`, `printenv`, `export -p`, `set`) is
refused without ending the run.

The hook is a soft layer: it reads command lines, not scripts (see the
README's known gaps). The ruleset is what makes `main` safe for real.
