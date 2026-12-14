# Sandbox reference: how a run works inside

The user guide is [`../README.md`](../README.md); the design and threat
model is [`design.md`](design.md). This page is the detail behind both:
what the runner does each round, the run folder, the credentials, the
image, the command policy, the network and the code layout.

## A run, step by step


`run` checks the plan and that Claude's token is stored, and, when the
plan has `## PRs`, that the GitHub identity works (the stored login's
token from `gh`, checked with `gh api user`, else a token minted for the
App; neither stored counts as a failure). If not: exit 10,
`blocked_auth`, before anything starts. `resume` makes the same checks,
and checks GitHub also when the last attempt stopped `blocked_auth` on
GitHub. Then `run` makes the id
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
stream-json --verbose`, plus `--model <model>` and `--effort <level>` when
the plan's frontmatter sets `model` (a model id or alias: letters, digits
and `-._:/[]@`) or `effort` (low, medium, high, xhigh or max); `plan check`
refuses other values. The checkpoint turn gets the same flags. The choice
is recorded as `model`/`effort` in `state.json`, shown by `ls` and the TUI,
and logged at the start of each attempt; `resume --plan edited.md` may
change it, and the runner log says from what to what. The prompt is on stdin: the rules (one step per
round; write `out/checkpoint.md` and `out/progress.jsonl`; deliver the
plan's `## PRs` lines as a stack of draft PRs with `sbx-pr`; how to
declare done or blocked), the time and spend left, the plan, the latest checkpoint and
any note from the runner. Credentials go in as `--env NAME` with the
values only in podman's environment: Claude's token always, the GitHub
App's one-repo token when the App is stored (without it only public
repos clone and nothing can be pushed), and the read-only AWS role's keys
(or, with `via profile <name>`, that SSO profile's current keys) when the
plan has an `AWS:` line; both refresh before a round when they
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
claim is dropped and its output goes into the next prompt. An agent's
`blocked_auth` whose summary is a proxy refusal (`CONNECT tunnel failed,
response 403`, `Post "https://…": Forbidden`) or names a host
`logs/proxy-access.log` shows DENIED becomes `agent_blocked` with the
`net <id> allow <host>` hint: the credential was never tried. `sbx-pr`
retries a git or gh call the proxy refuses once, after 5 seconds, then
says it was the proxy. Before each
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
   failed push, the commits go to `out/wip.bundle`. When `origin/<branch>`
   is already `HEAD` (nothing new to commit), there is nothing to push or
   bundle: the note says `<branch>` is up to date on origin. What happened is in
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

## The scout mirror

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

### Reporting into a lead's task

`run <plan> --scout-project P --scout-task T` (how `beagle crew` starts a
sandboxed worker) makes no `sandbox-<id>` project. Before creating the
run folder it checks that project `P` and its task `T` (a number, slug or
`NN-slug`) exist in the store and are open (`P` not `done`/`dropped`, `T`
not `done`/`skipped`), and refuses otherwise. `run.toml` and `state.json`
record `scout_project` and `scout_task` (the task's `NN-slug`). `resume`
keeps them unless given the flags again, and checks them again: a task
closed since then refuses the resume.

The agent still keeps its own project under `/sandbox/scout`, checked as
above, but only this reaches the store:

| Mirrored into `P` | How |
|---|---|
| The agent's log lines, the runner's events, the net changes | appended to `P/log.md` as `- **<now>** \`T\` sbx-<id>: <text>`, each line once (hashes in `<run>/logs/scout-forwarded`, so a resume doesn't repeat them) |
| A step summary | `steps 2/5 done; on 03-add-retry (working): Add retry`, when it changes |
| `beagle://sandbox/<id>` and each PR of the stack | added to `T`'s `links` when missing, with a `linked …` line |

The agent's `project.md`, its task files and their statuses are not
mirrored. Nothing is ever written to a status, so a sandbox can't mark the
lead's task done, blocked or working (the lines go straight into
`log.md`, not through `beagle scout log`, which would wake a paused
task). All of it is the agent's text, so before it is written terminal
escapes, control characters and bidi or zero-width characters are
removed, each line is one line of at most 300 characters, and the stamp
is the host's. At most 50 lines go per sync and 2000 per run. If `T` is
deleted, the mirror stops with an error in `mirror_error` instead of
recreating it.

`<run>/status.json`, rewritten at the same times:

```json
{ "id": "fix-retry-3f9a", "heartbeat": "2026-12-10T10:31:20Z",
  "status": "running", "attempt": 1, "round": 3, "max_rounds": 30,
  "cost_usd": 1.84,
  "task": { "id": "02-add-retry", "title": "Add retry", "status": "working" },
  "tasks": [1, 4], "progress": "retry added to the client",
  "stop_reason": null, "detail": null,
  "scout_project": "sandbox-fix-retry-3f9a", "scout_task": null,
  "mirror_error": null }
```

With a lead's task, `scout_project` is `P` and `scout_task` its `NN-slug`.

A `heartbeat` more than a minute old while `status` is `running` means
the runner is gone. The file is outside `out/`, so the agent can't write
it.

## Resume internals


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

## Credentials

### Claude

as `CLAUDE_CODE_OAUTH_TOKEN` through `podman exec --env NAME`, so it is
never on a command line or on disk; an auth error ends the run as
`blocked_auth`.

Nothing is billed per token on a subscription, so the plan's dollar budget
is checked against Claude Code's own estimate (`total_cost_usd`), alongside
the iteration and wall-clock limits.

### GitHub

(`src/github/`: an RS256 JWT signed with `ring`, then
`POST /app/installations/<id>/access_tokens` with `repositories: [name]`),
refuses one that comes back wider, and refreshes it with under 15 minutes
left. In the container, `gh` reads `GH_TOKEN` and git's credential helper
comes from `GIT_CONFIG_*` environment variables; the token is never in a
file. Commits are by `<app>[bot]`.

User mode (`beagle sandbox auth set-github-user <login> [--default]`,
`--remove <login>`, `--clear`; [`github-user.md`](github-user.md)) skips
the App. The Keychain keeps an allow-list of logins, each checked with
`gh api user` when added, one of them the default. A plan picks one with
`as <login>` at the end of `## Repo` (`owner/name, base main, as
<login>`), else it gets the default; a login not on the list, or no
login and no default, is `blocked_auth`. Before the clone and every round
the runner checks the login is still listed, takes `gh auth token
--hostname github.com --user <login>` (token variables cleared, never the
active account), checks it with `gh api user` when it changes (a different
account is `blocked_auth`), and commits as the profile name with its public
email, or `<id>+<login>@users.noreply.github.com` when it shows none.
A plan's frontmatter `author = "Name <email>"` replaces the author and
committer in either mode (`plan check` refuses another shape). Stored logins win over the App;
`--clear` goes back to it.

### AWS

```markdown
- AWS: s3, ec2, logs in us-east-1
- AWS: s3-objects in us-east-1      (also read S3 object contents)
```

The runner then assumes the read-only role `beagle-sandbox-readonly` in
your personal account (session `sandbox-<id>`, at most 1 hour, refreshed
before an iteration that would start with under 15 minutes left) and passes
only the temporary keys to the agent. The role is `ReadOnlyAccess` plus
explicit denies on writes, IAM, new credentials, secret values and (unless
`s3-objects`) S3 object reads; the full list is in
[`aws-setup.md`](aws-setup.md#what-the-role-can-and-cant-do).

```markdown
- AWS: s3, logs in us-east-1 via profile <your-sso-profile>
```

SSO mode: instead of the role, the runner takes short-term keys from the
Mac's current login for that named profile (`aws configure
export-credentials --profile <name> --format process`, AWS environment
cleared, only your AWS config and SSO cache read) and passes them the same
way, exporting again before a round with under 15 minutes left. `run` and
`resume` refuse a plan with an `AWS:` line whose credential isn't there
(not logged in, login expired, or no assumer key for the role) with
`blocked_auth` and the fix (`aws sso login --profile <name>`); plans
without one never touch AWS. An expired login mid-run is `blocked_auth`
too, resumable after logging in. The agent gets whatever the profile's
permission set allows, so use a read-only one; the proxy and the policy
hook still apply ([`aws-setup.md`](aws-setup.md#sso-mode-use-the-macs-current-aws-login)).
`beagle sandbox auth aws [--region <r>] [--profile <name>] <aws args…>`
runs one command with exactly a run's keys.

## The agent image

```sh
podman machine start                       # once per boot; podman is the runtime
beagle sandbox image build                 # builds beagle-sandbox:<beagle version>
```

[`deploy/Containerfile`](../deploy/Containerfile) is embedded in `beagle`, so
`image build` needs no checkout: it writes the file to a temp dir and runs
`podman build` there. The image is Debian bookworm-slim with git, gh, AWS
CLI v2, Node LTS, Claude Code, jq, ripgrep and curl, pinned by `ARG`s at
the top of the file, about 1 GB. It runs as user `agent` (uid 1000) with
no sudo installed, and holds no credentials or account IDs.

It sets no proxy either: the runner passes `HTTP_PROXY`, `HTTPS_PROXY` and
`NO_PROXY` (plus the lowercase forms) on `podman run`, pointing at the
sandbox's squid. Credentials go in per `podman exec` as `--env NAME`, never into a file.

### The command policy

The image carries Claude Code's managed settings,
[`deploy/policy/managed-settings.json`](../deploy/policy/managed-settings.json),
at `/etc/claude-code/managed-settings.json`. They allow the tools, deny a few
commands outright, lock out other hooks and permission rules
(`allowManagedHooksOnly`, `allowManagedPermissionRulesOnly`) and register
`/usr/local/bin/beagle-policy-hook` as the `PreToolUse` hook for Bash and
the file-editing tools. Both are root-owned on the read-only root.

The hook ([`lib/policy/`](../lib/policy), no dependencies, compiled in the
Containerfile's `policy` stage) gives each call one of three outcomes:
allow; refuse (exit 2, the reason goes to the model, the agent carries on);
or stop, for the design's forbidden list: it also writes
`/sandbox/out/stop.json` (`{"reason":"critical_command","summary",
"tool","command","time"}`, the first stop wins) and tells the agent to
checkpoint and end its turn. Every decision is appended to
`/sandbox/out/hook.jsonl`. Pushes, and `git push --force-with-lease` for
restacking, are allowed only to this sandbox's `sandbox/<id>/…` branches
and the stack branches the plan names (`branch_prefix`, `-> branch`),
never its base, `main` or `master`. The rule table is
[`lib/policy/tests/table.rs`](../lib/policy/tests/table.rs). Try it by hand:

```sh
echo '{"tool_name":"Bash","tool_input":{"command":"aws s3 rb s3://x"}}' |
  podman run --rm -i --tmpfs /sandbox/out:U beagle-sandbox:<version> \
  sh -c 'beagle-policy-hook; echo "exit $?"; cat /sandbox/out/stop.json'
```

The runner sets `BEAGLE_SANDBOX_OUT` (default `/sandbox/out`),
`BEAGLE_SANDBOX_ID` (pushes must go to `sandbox/<id>/…` or the plan's
named branches, read from `BEAGLE_SANDBOX_PLAN`) and
`BEAGLE_SANDBOX_REPO` (default `/work`).

### The browser image

```sh
beagle sandbox image build --browser       # the base, then beagle-sandbox-browser:<version> on it
```

[`deploy/Containerfile.browser`](../deploy/Containerfile.browser) adds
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
```

### The toolchains images

```sh
beagle sandbox image build --toolchains rust,python       # the base, then beagle-sandbox-python-rust:<version>
beagle sandbox image build --toolchains go,pnpm,terraform # the base, then beagle-sandbox-go-pnpm-terraform:<version>
beagle sandbox image build --browser --toolchains pnpm    # base, browser, then beagle-sandbox-browser-pnpm:<version>
```

A plan's `toolchains = [...]` (any of `go`, `pnpm`, `python`, `rust`,
`terraform`) picks an image with exactly that set, and its tag lists the
set in that fixed order: `toolchains = ["rust", "go"]` runs in
`beagle-sandbox-go-rust`, and with `browser = true` in
`beagle-sandbox-browser-go-rust`. `plan check` prints the image and the
`image build` command for it, and so does `run` when the image is missing.
Each image is built from
[`deploy/Containerfile.toolchains`](../deploy/Containerfile.toolchains)
`FROM` the base (or the browser image), with the set passed as the
`TOOLCHAINS` build argument; the file installs only what the set names, so
the base stays 1 GB and a plan carries only what it asked for.

| Toolchain | What the image gets | Where | Pin | Run-time hosts |
|---|---|---|---|---|
| `go` | the official tarball, plus gcc/make for cgo and `-race` | `/usr/local/go`; `GOPATH=/home/agent/go` | `GO_VERSION` + sha256 per arch | proxy.golang.org, sum.golang.org (added for the plan) |
| `pnpm` | pnpm's standalone binary (the `@pnpm/exe.linux-*` package) | `/usr/local/bin/pnpm` | `PNPM_VERSION` + sha256 per arch | registry.npmjs.org (a default) |
| `python` | Debian's python3 with venv and pip | `/usr/bin/python3` | Debian bookworm | pypi.org, files.pythonhosted.org (defaults) |
| `rust` | rustup, minimal profile plus clippy and rustfmt, stable; gcc, make, pkg-config, libssl-dev | `/opt/rustup`, `/opt/cargo`; `CARGO_HOME=/home/agent/.cargo` | stable at build time | crates.io, index.crates.io, static.crates.io (defaults) |
| `terraform` | HashiCorp's release binary; `CHECKPOINT_DISABLE=1` | `/usr/local/bin/terraform` | `TERRAFORM_VERSION` + sha256 per arch | registry.terraform.io, releases.hashicorp.com (added for the plan) |

Every toolchain is root-owned: the agent can run it, not swap it, and it
works under a read-only root filesystem. Caches (Go modules, crates, the
pnpm store) go to the agent's home, a tmpfs. Downloads happen only while
the image builds, outside the sandbox network; the go, pnpm and terraform
archives are checked against the sha256 sums pinned in the Containerfile
(bump a pin by editing its version and both sums). At run time each tool
uses the run's `HTTPS_PROXY`, and the runner adds the Go and Terraform
registries to a run's allowlist only when the plan lists go or terraform.
rustup reaches static.rust-lang.org only while the image builds, so a repo
pinning another Rust in `rust-toolchain.toml` fails at run time; a go.mod
asking for a newer Go fetches it through proxy.golang.org. Debian's Python
is externally managed: `pip install` goes in a venv (`python3 -m venv
.venv`).

Sizes (arm64): base 1.0 GB; `python-rust` 1.8 GB; `go-pnpm-terraform`
1.6 GB (terraform alone is a 120 MB binary).

Check by hand, through a sandbox network:

```sh
beagle sandbox net up tc-test sandbox/examples/plan.md   # a toolchains plan
podman exec sbx-tc-test-agent sh -c 'cd /tmp && cargo new -q x && cd x && echo "itoa = \"1\"" >> Cargo.toml && cargo build'
podman exec sbx-tc-test-agent sh -c 'cd /tmp && python3 -m venv v && v/bin/pip install requests'
# a plan with toolchains = ["go", "pnpm", "terraform"]:
podman exec sbx-tc-test-agent sh -c 'cd /tmp && mkdir g && cd g && go mod init x && go get golang.org/x/text'
podman exec sbx-tc-test-agent sh -c 'cd /tmp && mkdir p && cd p && pnpm init && pnpm add is-odd'
podman exec sbx-tc-test-agent sh -c 'cd /tmp && mkdir t && cd t && printf "terraform {\n required_providers {\n  null = { source = \"hashicorp/null\" }\n }\n}\n" > main.tf && terraform init'
beagle sandbox net down tc-test
```

## The network

The agent's pod sits on an `--internal` podman network, `sbx-<id>-net`,
with no route out. Its only exit is a squid container, `sbx-<id>-squid`,
beside the pod on both that network and `podman`
([`deploy/proxy/`](../deploy/proxy/)). Squid allows `CONNECT host:443` to the
hosts in `net/allow.txt` and refuses everything else, including plain HTTP
and any private or loopback address (the Mac, the LAN). It never decrypts
TLS: the host name is all it sees. Every request is one JSON line in the
run folder's `logs/proxy-access.log`:

```json
{"time":"2026-12-10T17:39:02Z","client":"10.89.0.3","method":"CONNECT","host":"example.com","port":"443","status":"403","result":"TCP_DENIED","req_bytes":114,"reply_bytes":3482,"ms":165}
```

`allow.txt` is the defaults (github.com, api.github.com,
.githubusercontent.com, api.anthropic.com, registry.npmjs.org, pypi.org,
files.pythonhosted.org, crates.io, index.crates.io, static.crates.io,
sts.amazonaws.com), the Go registries (proxy.golang.org, sum.golang.org)
for a plan whose `toolchains` lists go and Terraform's
(registry.terraform.io, releases.hashicorp.com) for one that lists
terraform, plus every host in the plan's `## Network` section (`*.example.com` or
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
place (never by renaming a new file over them), check through the proxy's
list helper that it sees the change, and append the change to
`logs/net-changes.jsonl` in the run folder. squid reads the lists through
that helper (`net/list-acl.sh`, an external ACL), which rereads them for
every request, so there is no `squid -k reconfigure`: a reconfigure denied
requests already in flight, unrelated ones included. A list it can't read
refuses everything (fails closed). A run whose proxy was started by an
older beagle (no `net/list-acl.sh`) still gets a reconfigure until it is
restarted.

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

## Layout

```text
tui/            the beagle-sandbox crate (lib `sandbox`): the CLI and the TUI
  src/lib.rs    ABOUT, run, help; plan new / plan check
  src/cli.rs    arguments → Command (pure)
  src/github/   the GitHub App: auth set-github/status/
                check-github, RS256 JWT (jwt.rs), installation tokens behind
                an Http trait (token.rs), the container's git/gh env (env.rs),
                user mode: auth set-github-user, gh's token for one named
                login checked with `gh api user` (user.rs), the allow-list
                of logins and the plan's pick (logins.rs)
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
  src/tui/      the live TUI (`beagle sandbox` with no arguments): run list,
                detail, traffic, confirms, keys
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
deploy/         the agent image's Containerfile, Containerfile.browser and
                Containerfile.toolchains
  proxy/        the squid image's Containerfile and squid.conf template
  policy/       managed-settings.json (Claude Code, /etc/claude-code/)
  aws/          readonly-role.yaml: the CloudFormation stack (user + role, no IDs)
docs/           design.md (design, threat model), reference.md (this page),
                github-setup.md, github-user.md, aws-setup.md
examples/       a filled plan
```
