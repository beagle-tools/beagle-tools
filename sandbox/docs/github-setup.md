# The sandbox's GitHub App: setup

The sandbox pushes branches and opens draft PRs as its own GitHub App, not
as you. The App can write code and pull requests on the repos you choose
and nothing else; rulesets on `main` make merging and pushing to `main`
impossible for it, whatever the agent tries. Each run gets a 1-hour token
for the plan's one repo, minted from the App's private key in your
Keychain (`sandbox/docs/design.md`, "Credentials").

You do this once (about 10 minutes), plus step 5 for each repo you add
later.

## 1. Create the App on your personal account

1. Sign in to github.com as your **personal** account. Check the avatar in
   the top right: the App must belong to that account, never to an
   organization or to a work account.
2. Open <https://github.com/settings/apps> (avatar → **Settings** →
   **Developer settings** → **GitHub Apps**) and click **New GitHub App**.
3. **GitHub App name**: `beagle-sandbox-` plus a short suffix of your own,
   e.g. `beagle-sandbox-7q2k`. App names are global, so pick a suffix
   nobody has taken. Commits will show as `<name>[bot]`.
4. **Homepage URL**: your profile, `https://github.com/<you>`.
5. **Identifying and authorizing users**: leave **Callback URL** empty;
   leave **Request user authorization (OAuth) during installation** and
   **Enable Device Flow** unchecked.
6. **Post installation**: leave **Setup URL** empty.
7. **Webhook**: uncheck **Active**. The App needs no webhook, and the
   URL and secret fields go away.
8. **Permissions** → **Repository permissions**, set exactly these and leave
   every other one at **No access**:
   - **Contents**: **Read and write**
   - **Pull requests**: **Read and write**
   - **Metadata**: **Read-only** (GitHub sets this for you, and it is
     required)

   Leave all **Organization permissions** and **Account permissions** at
   **No access**.
9. **Subscribe to events**: nothing (it's greyed out without a webhook).
10. **Where can this GitHub App be installed?**: **Only on this account**.
11. Click **Create GitHub App**.

## 2. Note the App ID and generate the private key

1. You land on the App's **General** page. Under **About**, copy the
   **App ID** (a number). That's `--app-id` below.
2. Scroll to **Private keys** and click **Generate a private key**. Your
   browser downloads `<app-name>.<date>.private-key.pem`. Leave it where it
   is for now; step 4 stores it and you delete it after.

## 3. Install it on selected repos only

1. In the left sidebar of the App's settings, click **Install App**, then
   **Install** next to your personal account.
2. Choose **Only select repositories** and pick the repos the sandbox may
   work on (start with one test repo). Never **All repositories**.
3. Click **Install**. You land on
   `https://github.com/settings/installations/<number>`: that number is
   the **installation ID**, `--installation-id` below.

To add a repo later: <https://github.com/settings/installations> →
**Configure** next to the App → **Repository access** → **Select
repositories** → add it → **Save**. Then do step 5 for it.

## 4. Store the App in the Keychain, then delete the key file

```sh
beagle sandbox auth set-github \
  --app-id <App ID> \
  --installation-id <installation ID> \
  --key ~/Downloads/<app-name>.<date>.private-key.pem
```

`set-github` checks the IDs are numbers and the key is a usable RSA key,
then stores all three in the macOS Keychain (service
`beagle-sandbox.github.v2`). It never prints the key. Then delete the file
it names, and empty the Trash if you dragged it there:

```sh
rm ~/Downloads/<app-name>.<date>.private-key.pem
beagle sandbox auth status   # github: App … (installation …), private key stored …
```

If you lose the key, generate a new one on the App's page (step 2), store
it again with `set-github`, and **Delete** the old key on the App's page.

## 5. Protect `main` on every target repo

The App's token can push to any branch it can see. A ruleset on the
default branch is what stops it merging or pushing to `main`. On each repo
the App is installed on:

1. Open the repo → **Settings** → **Rules** → **Rulesets** → **New
   ruleset** → **New branch ruleset**.
2. **Ruleset Name**: `protect-main`. **Enforcement status**: **Active**.
3. **Bypass list**: leave it empty. Never add the App (or "Deploy keys",
   or an integration) here.
4. **Target branches** → **Add target** → **Include default branch**.
5. **Rules**, turn on:
   - **Restrict deletions** (on by default)
   - **Require a pull request before merging**, with **Required
     approvals** set to `1`. This is what makes a direct push to `main`
     fail.
   - **Block force pushes** (on by default)
6. Click **Create**.

Rulesets on a private repo need GitHub Pro; on a free plan, use a public
test repo or a classic branch protection rule instead (**Settings** →
**Branches** → **Add classic branch protection rule**, pattern `main`:
**Require a pull request before merging**, **Do not allow bypassing the
above settings**; leave **Allow force pushes** and **Allow deletions**
off).

Recommended, so the App can only touch sandbox branches: a second branch
ruleset `sandbox-branches-only`, **Active**, **Bypass list** → **Add
bypass** → **Repository admin** (you, not the App), **Target branches** →
**Include all branches** and **Exclude by pattern** `sandbox/**`, rules
**Restrict creations**, **Restrict updates** and **Restrict deletions**.

## 6. Check it holds

From a fresh **HTTPS** clone of a target repo (`git clone
https://github.com/<you>/<repo>.git`). First make sure your own git config
doesn't rewrite GitHub URLs to SSH, which would push as you instead of the
App: `git config --get-regexp '^url\.'` must print nothing.

```sh
cd <repo>
beagle sandbox auth check-github <you>/<repo>
#  github: token for <you>/<repo> only (contents: write, pull_requests: write, metadata: read), expires in 60 min
#  github: commits by <app-name>[bot] <…+<app-name>[bot]@users.noreply.github.com>

# Must FAIL (GH013 repository rule violations):
beagle sandbox auth check-github <you>/<repo> -- git push origin HEAD:main

# Must work: a sandbox branch and a draft PR.
git switch -c sandbox/setup-check/01-check
git commit --allow-empty -m "sandbox setup check"
beagle sandbox auth check-github <you>/<repo> -- git push origin sandbox/setup-check/01-check
beagle sandbox auth check-github <you>/<repo> -- gh pr create --draft \
  --head sandbox/setup-check/01-check --title "sandbox setup check" --body "delete me"

# Must FAIL: merging (the PR needs an approval the App can't give itself).
beagle sandbox auth check-github <you>/<repo> -- gh pr merge sandbox/setup-check/01-check --merge
```

`check-github -- <command>` refuses, without running anything, unless the
current folder's `origin` push URL is `https://github.com/<you>/<repo>`
(with or without `.git`): run from a checkout of some other repo, or an
SSH clone, `git push origin …` would act on the wrong repo or as you. It
then runs the command on your Mac with exactly the
environment a sandbox gets: `GH_TOKEN`, a git credential helper that reads
it from the environment, and the App's bot as author. The token is never
printed or written to a file. Close the test PR and delete the branch
afterwards (as yourself, in the browser).

## What the sandbox does with it

Per run, the runner mints a token with `repositories: [<repo>]` and only
the three permissions above, and refuses (and revokes) a token that comes
back wider. It is refreshed when less than 15 minutes are left. Inside the
container, `gh` reads `GH_TOKEN`; `git` gets a credential helper through
`GIT_CONFIG_*` environment variables, so nothing is written to
`.git/config`; commits are by `<app-name>[bot]`.
