# sandbox

> **Status: in progress.** Built: the plan file, the agent image, the
> egress proxy, the credentials (`auth set-claude`, `set-github`,
> `set-aws`), the runner (`run`, `ls`, `logs`, `stop`, `doctor`), its
> graceful stop (final checkpoint, WIP push), `resume`, and progress in
> scout (the `sandbox-<id>` mirror and `status.json`).

`beagle sandbox run plan.md` starts a Claude agent inside a small,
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

A plan is Markdown: TOML frontmatter between `+++` lines, then these `##`
sections, each filled in. The frontmatter needs `title`; add
`browser = true` when the plan has to drive a web page (it then runs in the
browser image, below, and `plan check` says so).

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

`plan check` fails on a `browser` that isn't `true` or `false`, a missing,
empty or duplicate section, an unknown
`##` heading, any `<placeholder>` left from the template (use backticks for
a literal `<id>`), a Repo without `owner/name` and `base <branch>`, a Done
when without a checklist item, a PRs line that isn't `NN-slug: …` in
order, and a Budget it can't read. Budget is comma-separated clauses in any
order, each optional: `2h` (or `90m`, `1h30m`), `15 iterations`, `$10`,
`4g memory`, `4 CPUs`, `3 rounds without progress`; anything left out
keeps the default (4h, 30 iterations, $20, 3 rounds without progress).

## Running a plan

```sh
beagle sandbox doctor                      # podman, the machine, images, tmux, Claude's token
beagle sandbox run fix-retry.md            # in the foreground; exit code = the stop reason
beagle sandbox run fix-retry.md --detach   # in tmux session beagle-sandbox-<id>; survives the terminal
beagle sandbox run fix-retry.md --max-rounds 1   # cap the plan's iterations for a quick try
beagle sandbox                             # the TUI: every run, live; stop, resume, traffic
beagle sandbox ls                          # every run: status, attempt, round, spend, stop reason
beagle sandbox logs fix-retry-3f9a -f      # the runner's log, with the agent's text and tool calls
beagle sandbox stop fix-retry-3f9a         # end the round, tear down; the reason is `killed`
beagle sandbox resume fix-retry-3f9a       # continue a stopped run as its next attempt, same id
```

`run` checks the plan and that Claude's token is stored (if not: exit 10,
`blocked_auth`, before anything starts), then makes the id
`<plan slug>-<4 hex>` and the run folder
`~/.local/state/beagle/sandbox/<id>/` (`plan.md`, `run.toml`,
`state.json`, `checkpoint.md`, `checkpoints/`, `out/`, `scout/`, `net/`,
`logs/`). The runner starts the podman machine if it is down, builds the
proxy image if missing (the agent image must be built), and brings up the
network, squid and the pod. The agent container gets `out/` and `scout/`
read-write at `/sandbox/out` and `/sandbox/scout`, the plan read-only at
`/sandbox/plan.md`, a `sbx-<id>-work` volume at `/work`, and 4g / 4 CPUs /
512 pids (the plan's Budget can change memory and CPUs). The repo is
cloned into `/work` over HTTPS through the proxy; your own checkout is
never mounted.

Each round is one `podman exec -u agent … claude -p --output-format
stream-json --verbose`, the prompt on stdin: the rules (one step per
round; write `out/checkpoint.md` and `out/progress.jsonl`; deliver the
plan's `## PRs` lines as a stack of draft PRs with `sbx-pr`; how to
declare done or blocked), the time and spend left, the plan, the latest checkpoint and
any note from the runner. Credentials go in as `--env NAME` with the
values only in podman's environment: Claude's token always, the GitHub
App's one-repo token when the App is stored (without it only public
repos clone and nothing can be pushed), and the read-only AWS role's keys
when the plan has an `AWS:` line; both refresh before a round when they
have under 15 minutes left. The stream goes to `logs/round-NNN.jsonl`, the
budget tally and the auth-failure check; a 401 cuts the round at once.
Auth failures count from Claude's own errors and from a failed tool's
output: AWS `ExpiredToken`/`InvalidClientTokenId`, GitHub `Bad
credentials` from git or gh, a Claude 401.

After each round the runner reads, in order: an auth failure
(`blocked_auth`); a `"decision":"stop"` line in `out/hook.jsonl`
(`critical_command`, even if the agent deleted `stop.json`; the hook log
then moves to `logs/hook.jsonl`); and `out/stop.json`. The agent may set
`done`, `agent_blocked`, `blocked_auth` or `critical_command`. For `done`
the runner runs every Done-when item that is one code span
(`` `cargo test -p widgets-client` ``) in `/work`; if one fails, the
claim is dropped and its output goes into the next prompt. Before each
round it checks `beagle sandbox stop` (`stop.request`), SIGINT/SIGTERM/
SIGHUP (`killed`), the round and spend limits (`budget`) and the wall
clock (`timeout`, also checked while a round runs). After it, N rounds
in a row (the Budget's, default 3) with no new commit, no change under
`scout/` and no new or changed file in `out/` stop it as `no_progress`.
`state.json` (status,
round, turns, spend, stop reason, exit code, detail) is rewritten after
every change.

Every stop ends the same way before teardown:

1. **Checkpoint.** If the agent saved no valid checkpoint in the
   stopping round and can still run (not `blocked_auth` on Claude, not a
   signal, not a Claude that stopped answering), it gets one more
   `claude -p` turn, through the same policy hook, capped at 3 minutes
   and 6 turns, to write `out/checkpoint.md` in the design's format. If
   it can't, or the turn fails, times out or writes something invalid,
   the runner writes the checkpoint itself from `state.json`, the tail of
   `runner.log`, the hook's refusals and git (`written_by = "runner"`).
2. **WIP push.** Uncommitted work becomes one `WIP: sandbox <id> stopped
   (<reason>)` commit, pushed with `git push origin
   HEAD:refs/heads/<branch>` (no force): the current `sandbox/<id>/NN-…`
   branch, else `sandbox/<id>/wip`, never the base. With no GitHub
   token, or `blocked_auth` on GitHub, it is skipped; then, as after a
   failed push, the commits go to `out/wip.bundle`. What happened is in
   the log, the checkpoint (`## In progress`) and `state.json`.
3. **Record.** The checkpoint is stamped (`sandbox`, `attempt`,
   `iteration`, `time`, `stop_reason`, `branch`, `head`) and saved as
   `checkpoint.md` and `checkpoints/NNN.md`; `state.json` gets
   `checkpoint`, `checkpoint_by`, `pushed` and `push`.

A failure in any step is logged and the teardown runs anyway: it removes the pod, squid, the network and the
volume, and stops the podman machine when no other `sbx-*` pod is left
(the log says why not otherwise). A run that can't start (podman, a
missing image, the clone) ends `failed` with exit 1.

`stop` writes `stop.request` and waits (up to 6 minutes) for the
runner's checkpoint, push and teardown. If the
runner is gone (killed, the Mac restarted), `stop` tears the sandbox down
itself and records `killed`; `ls` shows such a run as `orphaned`.

### Progress in scout

The agent keeps its own scout project in
`/sandbox/scout/sandbox-<id>/` (`<run>/scout/sandbox-<id>/`): the
runner makes `project.md` from the plan's title, and the prompt tells the
agent the format for `tasks/NN-slug.md` and `log.md`. There is no
`beagle` in the image, so the agent writes the files itself.

The runner mirrors that project into your scout store (wherever
`beagle scout root` points) as project `sandbox-<id>`, after every
`state.json` write and every 10 s while a round runs, so
`beagle scout show sandbox-<id>`, the scout TUI and the phone follow it.
Before copying it checks what the agent wrote: only `project.md`,
`log.md` and `tasks/NN-slug.md`, regular files (no symlinks), 256 KiB
each (2 MiB for `log.md`), at most 200 tasks, and frontmatter with
exactly scout's keys and statuses. Anything else is left out and said
once in `runner.log`. The mirror is a read-only copy marked by the link
`beagle://sandbox/<id>` in its `links`; a `sandbox-<id>` folder without
that link is never overwritten. Its `log.md` is the agent's log merged by
time with the runner's events (`logs/scout-events.log`: attempt start,
each round, the stop and its push) and the `net block`/`allow` changes
(`logs/net-changes.jsonl`).

`<run>/status.json`, rewritten at the same times:

```json
{ "id": "fix-retry-3f9a", "heartbeat": "2026-12-10T10:31:20Z",
  "status": "running", "attempt": 1, "round": 3, "max_rounds": 30,
  "cost_usd": 1.84,
  "task": { "id": "02-add-retry", "title": "Add retry", "status": "working" },
  "tasks": [1, 4], "progress": "retry added to the client",
  "stop_reason": null, "detail": null,
  "scout_project": "sandbox-fix-retry-3f9a", "mirror_error": null }
```

A `heartbeat` more than a minute old while `status` is `running` means
the runner is gone. The file is outside `out/`, so the agent can't write
it.

### Watching runs: the TUI

`beagle sandbox` with no arguments, on a terminal, opens a live view of
every run folder (off a terminal it prints the help). It re-reads the
folders every 2 seconds.

```text
╭ sandboxes · 3 runs · 1 live ──────────────────────────────────────────────╮
│  ID             PLAN               STATUS   ATT ROUND SPEND / BUDGET  ...  │
│▶ fix-retry-3f9a Fix the retry loop running  1   3/10  $1.25 / $5.00   ...  │
│  add-docs-77c1  Write the API docs blocked  2   4/10  $2.10 / $5.00   ...  │
╰───────────────────────────────────────────────────────────────────────────╯
```

- **List**: id, plan title, status (`running`, `blocked` for
  `blocked_auth`/`agent_blocked`/`critical_command`, `done`, `stopped` on a
  limit, `killed`, `failed`, `orphaned` when the runner is gone), attempt,
  round, spend against the budget, runtime across attempts and the newest
  `runner.log` line.
- **`enter`**: the run's overview: `state.json` and `status.json` fields,
  the PR stack (`out/stack.json` while it runs, else the last stop's
  `stack`, else the checkpoint's `prs`, else the plan's `## PRs` marked
  planned), the latest `checkpoint.md` rendered, and the tail of
  `runner.log`.
- **`n`** (or `tab`): its traffic, the same rows as `net <id>`, live.
  **`d`** blocks and **`a`** allows the host under the cursor, after a
  `y`/`n` confirm, through `net <id> block|allow`.
- **`s`** stops and **`R`** resumes (`resume <id> --detach`), each after a
  confirm. They run in the background as the same commands, with their
  output in `<run>/logs/tui-<verb>.log`; the footer says how they ended.
- **`o`** pages `beagle scout show sandbox-<id>`; **`y`/`Y`/`i`** copy the id,
  the `beagle://sandbox/<id>` link or a traffic row; **`r`** reloads;
  **`?`** lists the keys; **`q`** quits.

`r` and `b` keep their meaning from every beagle TUI (reload, back), which
is why resume is `R` and block is `d` (deny). The scout TUI badges
`sandbox-<id>` mirrors with a magenta `sandbox` tag.

## Resuming a stopped run

```sh
beagle sandbox resume fix-retry-3f9a                       # after fixing the blocker (e.g. auth set-claude)
beagle sandbox resume fix-retry-3f9a --plan fix-retry.md   # with an edited plan (same repo): its Budget applies
beagle sandbox resume fix-retry-3f9a --max-rounds 2        # allow 2 more rounds; -d / --detach as for run
```

`resume` refuses a run that is still running (stop it first; an
`orphaned` one needs `stop` to tear it down) or that ended `done`. It
keeps the id and run folder, bumps `attempt` in `run.toml` and writes a
new `state.json` with `attempt` and `parent` (the last attempt's number,
stop reason, detail, checkpoint `branch`/`head`, whether it was pushed or
bundled). Rounds, turns, spend and wall-clock time carry over, so the
plan's Budget counts across attempts: a run that used its limits is
refused until `--plan` (an edited plan, whose Budget then applies, and
which replaces `plan.md`) or `--max-rounds N` (N more rounds, within the
plan's iterations) makes room. Without either, an earlier `run
--max-rounds` cap stays.

The new attempt gets fresh credentials and new containers, as `run`
does. After the clone the runner checks out the checkpoint's `branch`:
from `out/wip.bundle` when the last attempt couldn't push (`git bundle
verify`, then `git fetch <bundle> HEAD:<branch>`), else from origin (a
pushed branch that can't be fetched fails the attempt), else as a new
branch from the base when nothing was saved. The first prompt says which
attempt this is, why the last one stopped, where `/work` stands (and if
`HEAD` differs from the checkpoint's `head`), and lists the scout project
under `/sandbox/scout`, before the checkpoint as usual. The last stop's
`out/stop.json`, draft checkpoint and `stop.request` are cleared first.

## Claude's token

The agent signs in with a long-lived subscription token, not an API key:

```sh
claude setup-token                         # opens the browser; prints the token
pbpaste | beagle sandbox auth set-claude   # after copying it; or run it bare and paste
beagle sandbox auth status                 # says whether it is stored; never prints it
```

`set-claude` reads the token from stdin (echo off at a terminal) and keeps
it in the macOS Keychain, service `beagle-sandbox.claude-oauth-token`.
Run it again to replace the token, and after a `beagle` upgrade if `status`
says the Keychain wants approval. The runner hands it to each `claude -p`
as `CLAUDE_CODE_OAUTH_TOKEN` through `podman exec --env NAME`, so it is
never on a command line or on disk; an auth error ends the run as
`blocked_auth`.

Nothing is billed per token on a subscription, so the plan's dollar budget
is checked against Claude Code's own estimate (`total_cost_usd`), alongside
the iteration and wall-clock limits.

## The GitHub App

The sandbox has its own GitHub identity: a GitHub App on your personal
account, installed on chosen repos, with contents and pull-requests write
only. Set it up once with [`docs/github-setup.md`](docs/github-setup.md)
(create the App, protect `main`, then):

```sh
beagle sandbox auth set-github --app-id <n> --installation-id <n> --key app.pem
rm app.pem                                         # the Keychain has it
beagle sandbox auth status                         # what is stored (never the values)
beagle sandbox auth check-github acme/widgets      # mint a token for that repo, show its scope
beagle sandbox auth check-github acme/widgets -- git push origin HEAD:main   # must be rejected
```

Each run mints a 1-hour installation token for the plan's one repo
(`src/github/`: an RS256 JWT signed with `ring`, then
`POST /app/installations/<id>/access_tokens` with `repositories: [name]`),
refuses one that comes back wider, and refreshes it with under 15 minutes
left. In the container, `gh` reads `GH_TOKEN` and git's credential helper
comes from `GIT_CONFIG_*` environment variables; the token is never in a
file. Commits are by `<app>[bot]`.

## The agent image

```sh
podman machine start                       # once per boot; podman is the runtime
beagle sandbox image build                 # builds beagle-sandbox:<beagle version>
```

[`deploy/Containerfile`](deploy/Containerfile) is embedded in `beagle`, so
`image build` needs no checkout: it writes the file to a temp dir and runs
`podman build` there. The image is Debian bookworm-slim with git, gh, AWS
CLI v2, Node LTS, Claude Code, jq, ripgrep and curl, pinned by `ARG`s at
the top of the file, about 1 GB. It runs as user `agent` (uid 1000) with
no sudo installed, and holds no credentials or account IDs.

It sets no proxy either: the runner passes `HTTP_PROXY`, `HTTPS_PROXY` and
`NO_PROXY` (plus the lowercase forms) on `podman run`, pointing at the
sandbox's squid, and pipes credentials into the tmpfs `/run/creds`.

### The command policy

The image carries Claude Code's managed settings,
[`deploy/policy/managed-settings.json`](deploy/policy/managed-settings.json),
at `/etc/claude-code/managed-settings.json`. They allow the tools, deny a few
commands outright, lock out other hooks and permission rules
(`allowManagedHooksOnly`, `allowManagedPermissionRulesOnly`) and register
`/usr/local/bin/beagle-policy-hook` as the `PreToolUse` hook for Bash and
the file-editing tools. Both are root-owned on the read-only root.

The hook ([`lib/policy/`](lib/policy), no dependencies, compiled in the
Containerfile's `policy` stage) gives each call one of three outcomes:
allow; refuse (exit 2, the reason goes to the model, the agent carries on);
or stop, for the design's forbidden list: it also writes
`/sandbox/out/stop.json` (`{"reason":"critical_command","summary",
"tool","command","time"}`, the first stop wins) and tells the agent to
checkpoint and end its turn. Every decision is appended to
`/sandbox/out/hook.jsonl`. `git push --force-with-lease` is allowed only to
this sandbox's `sandbox/<id>/…` branches, for restacking. The rule table is
[`lib/policy/tests/table.rs`](lib/policy/tests/table.rs). Try it by hand:

```sh
echo '{"tool_name":"Bash","tool_input":{"command":"aws s3 rb s3://x"}}' |
  podman run --rm -i --tmpfs /sandbox/out:U beagle-sandbox:<version> \
  sh -c 'beagle-policy-hook; echo "exit $?"; cat /sandbox/out/stop.json'
```

The runner sets `BEAGLE_SANDBOX_OUT` (default `/sandbox/out`),
`BEAGLE_SANDBOX_ID` (pushes must go to `sandbox/<id>/…`) and
`BEAGLE_SANDBOX_REPO` (default `/work`).

### The browser image

```sh
beagle sandbox image build --browser       # the base, then beagle-sandbox-browser:<version> on it
```

[`deploy/Containerfile.browser`](deploy/Containerfile.browser) adds
Playwright (pinned, global, `require("playwright")` works from any script)
and Chromium's headless shell to the base, about 1.4 GB in all. It is a
separate image so plans that don't need a browser keep the 1 GB one; a plan
opts in with `browser = true`. Chromium takes its proxy from
`HTTPS_PROXY`, like everything else in the image.

Smoke test (run as `agent`, hardened as the runner will run it):

```sh
mkdir -p out && cat > shot.js <<'JS'
const { chromium } = require("playwright");
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto("https://example.com");
  await page.screenshot({ path: "/out/example.png" });
  await browser.close();
})();
JS
podman run --rm --read-only --cap-drop=all --security-opt no-new-privileges \
  --tmpfs /tmp --tmpfs /home/agent:U -v "$PWD/shot.js:/shot.js:ro" -v "$PWD/out:/out:U" \
  beagle-sandbox-browser:<version> node /shot.js   # writes out/example.png

## The network

The agent's pod sits on an `--internal` podman network, `sbx-<id>-net`,
with no route out. Its only exit is a squid container, `sbx-<id>-squid`,
beside the pod on both that network and `podman`
([`deploy/proxy/`](deploy/proxy/)). Squid allows `CONNECT host:443` to the
hosts in `net/allow.txt` and refuses everything else, including plain HTTP
and any private or loopback address (the Mac, the LAN). It never decrypts
TLS: the host name is all it sees. Every request is one JSON line in the
run folder's `logs/proxy-access.log`:

```json
{"time":"2026-12-10T17:39:02Z","client":"10.89.0.3","method":"CONNECT","host":"example.com","port":"443","status":"403","result":"TCP_DENIED","req_bytes":114,"reply_bytes":3482,"ms":165}
```

`allow.txt` is the defaults (github.com, api.github.com,
.githubusercontent.com, api.anthropic.com, registry.npmjs.org, pypi.org,
files.pythonhosted.org, crates.io, static.crates.io, sts.amazonaws.com)
plus every host in the plan's `## Network` section (`*.example.com` or
`.example.com` allows a domain and its subdomains). A plan with an `AWS:`
line in `## May` also gets its regions' STS and service endpoints (see
"AWS" below).
`net/block.txt` refuses hosts even when allowed.

Watch a running sandbox's traffic, and block or allow a domain without a
restart:

```sh
beagle sandbox net demo                  # the access log as rows; follows on a terminal
beagle sandbox net demo --json           # JSON lines, with "allowed": true/false added
beagle sandbox net demo --no-follow      # print what is there and exit (--follow to keep going)
beagle sandbox net demo block api.github.com   # refused from the next request on
beagle sandbox net demo allow api.github.com   # lifts the block (and allows a new host)
beagle sandbox net demo rules            # the allow and block lists
```

A domain is a host name or `.example.com` for a domain and its
subdomains; nothing else is accepted. `block`/`allow` rewrite the lists in
place (never by renaming a new file over them: squid then sometimes
can't read the file and blocks nothing), run `squid -k reconfigure` in the
proxy, check its log for an unreadable list, and append the change to
`logs/net-changes.jsonl` in the run folder.

`run` writes `net/allow.txt` only when the run folder has none, so the
run owns the list: domains allowed mid-run survive the network coming up
again. Squid resolves names through gvproxy only (`dns_nameservers`):
podman also hands it the internal network's DNS, which refuses outside
names.

The network can still be brought up on its own by hand (hidden from
`--help`):

```sh
beagle sandbox net up demo [plan.md]   # run folder, proxy image, network, squid, pod + agent
podman exec sbx-demo-agent curl -sS https://api.github.com/zen   # allowed
podman exec sbx-demo-agent curl -sS https://example.com          # 403 from squid
beagle sandbox net down demo            # removes pod, squid, network; keeps the run folder
```

## AWS

A plan gets AWS credentials only when its `## May` section says so:

```markdown
- AWS: s3, ec2, logs in us-east-1
- AWS: s3-objects in us-east-1      (also read S3 object contents)
```

The runner then assumes the read-only role `beagle-sandbox-readonly` in
your personal account (session `sandbox-<id>`, at most 1 hour, refreshed
before an iteration that would start with under 15 minutes left) and passes
only the temporary keys to the agent. The role is `ReadOnlyAccess` plus
explicit denies on writes, IAM, new credentials, secret values and (unless
`s3-objects`) S3 object reads. One-time setup, about five commands:
[`docs/aws-setup.md`](docs/aws-setup.md).

```sh
beagle sandbox auth set-aws   # stdin: `aws iam create-access-key` JSON for beagle-sandbox-assumer
beagle sandbox auth status    # whether the key is stored (never prints it)
```

A filled plan: [`examples/plan.md`](examples/plan.md). The whole design
(containers, network, identities, stop reasons, checkpoints):
[`docs/design.md`](docs/design.md).

## Layout

```text
tui/            the beagle-sandbox crate (lib `sandbox`), CLI only
  src/lib.rs    ABOUT, run, help; plan new / plan check
  src/cli.rs    arguments → Command (pure)
  src/github/   the GitHub App: auth set-github/status/
                check-github, RS256 JWT (jwt.rs), installation tokens behind
                an Http trait (token.rs), the container's git/gh env (env.rs)
  src/image.rs  image build: the embedded Containerfiles, podman behind a trait
  src/image/policy.rs  the policy files written into the build context
  src/net/      allowlist + squid.conf from a plan (mod.rs); podman commands,
                hidden net up/down (podman.rs); tests
  src/plan/     the template (mod.rs), splitting (parse.rs), check.rs, tests
  src/run/      the runner: run/ls/logs/stop/doctor (mod.rs, control.rs), the
                run folder and state.json (folder.rs), the loop (runner.rs),
                its seams (hooks.rs: clock, OnStop), podman (engine.rs),
                credential providers (creds.rs, providers.rs), the prompt,
                stop signals and Done-when checks; tests with a fake podman
                and a fake claude stream (fake.rs, tests_loop.rs)
  src/aws/      the plan's AWS: line and endpoints (plan.rs), the assumer key
                in the Keychain via auth (store.rs), STS via the aws CLI
                and refresh (sts.rs)
lib/policy/     beagle-sandbox-policy: the PreToolUse hook (bin beagle-policy-hook)
                and sbx-pr, the stacked draft PRs (bin sbx-pr)
  src/shell.rs  command line → simple commands (&&, ;, |, $( ), heredocs)
  src/rules.rs  one command → allow / refuse / stop; vcs.rs git+gh+sbx-pr, aws.rs aws+curl
  src/stack.rs  the plan's PRs, out/stack.json, PR bodies; sbx_pr.rs, restack.rs the CLI
  tests/        table.rs (the rule table), hook.rs (the binary end to end),
                stack.rs, sbx_pr.rs (a temp bare repo and a fake gh)
deploy/         the agent image's Containerfile, and Containerfile.browser
  proxy/        the squid image's Containerfile and squid.conf template
  policy/       managed-settings.json (Claude Code, /etc/claude-code/)
  aws/          readonly-role.yaml: the CloudFormation stack (user + role, no IDs)
docs/design.md  the design and threat model
examples/       a filled plan
```
