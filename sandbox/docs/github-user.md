# Running the sandbox as your own GitHub login

The default identity is a GitHub App ([`github-setup.md`](github-setup.md)):
a bot that can only touch the repos you install it on. **User mode** is the
other option: the sandbox's `git` and `gh` run as your own personal GitHub
login, so commits and draft PRs show as you. It takes one command and no
App, at a cost: the token is your login's token, so it can reach every repo
that login can. Only the policy hook (below) and the repo's rulesets stand
between the agent and that reach.

Pick one login for this and keep it personal. If `gh` on your Mac holds
several accounts, the sandbox never uses the *active* one: it uses only
the login you name here, and refuses a token that GitHub says belongs to
anyone else.

## 1. Sign that login in to gh

```sh
gh auth login                       # once; adds <your-login> next to any other accounts
gh auth status                      # <your-login> should be listed (active or not)
```

Don't `gh auth switch`: the sandbox doesn't care which account is active.

## 2. Tell the sandbox which login to use

```sh
beagle sandbox auth set-github-user <your-login>
#  stored GitHub login <your-login> (beagle-sandbox.github.v2): sandbox commits
#  and PRs will be by <Your Name> <<id>+<your-login>@users.noreply.github.com>
```

It checks before storing: `gh auth token --user <your-login>` must give a
token, and `gh api user` with that token must answer `<your-login>`. Only
the login is stored (Keychain, service `beagle-sandbox.github.v2`, account
`user-login`), never the token. A stored login wins over the App; to go
back to the App:

```sh
beagle sandbox auth set-github-user --clear
```

`beagle sandbox auth status` and `beagle sandbox doctor` say which
identity runs will use.

## 3. Protect the default branch anyway

Keep the `protect-main` ruleset from
[`github-setup.md` step 5](github-setup.md#5-protect-main-on-every-target-repo)
on every repo a plan names, with an **empty bypass list**: rulesets bind
repo admins too, so even your own token can't push to `main` or merge
without a review. That is the hard limit; the hook is the fast one.

## 4. Check it

```sh
beagle sandbox auth check-github <your-login>/<repo>
#  github: as user <your-login> (gh's token for that login; not limited to <your-login>/<repo>: …)
#  github: commits by <Your Name> <<id>+<your-login>@users.noreply.github.com>

# Must FAIL (the ruleset), from an HTTPS clone of the repo:
cd <repo>
beagle sandbox auth check-github <your-login>/<repo> -- git push origin HEAD:main
```

With a command, `check-github` first checks that the current folder's
`origin` push URL is `https://github.com/<your-login>/<repo>` (with or
without `.git`) and refuses without running anything otherwise. Your token
reaches every repo you can push to, so from a checkout of another repo the
same command would push there.

## What a run does with it

Before the clone and before every round, the runner (on your Mac, as you)
runs `gh auth token --hostname github.com --user <your-login>` with
`GH_TOKEN`, `GITHUB_TOKEN` and `GH_HOST` cleared, so no other token can
leak in, and checks the answer with `gh api user` whenever the token
changes. A missing token or a token for a different account stops the run
as `blocked_auth` before anything is pushed.

The container gets the same variables as with the App: `GH_TOKEN`, git's
env-only credential helper (`GIT_CONFIG_*`), and `GIT_AUTHOR_*` /
`GIT_COMMITTER_*` set to your profile name and your GitHub noreply address
`<id>+<your-login>@users.noreply.github.com`, looked up at run time. The
token is in no file.

## What the hook blocks

The command policy (`sandbox/lib/policy`, rows in `tests/table.rs` and
`tests/as_user.rs`) ends the run (`critical_command`) on:

- pushes to the default branch or anywhere outside `sandbox/<id>/…`,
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
