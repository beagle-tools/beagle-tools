# sandbox

> **Status: in progress.** Built so far: the plan file (`plan new`,
> `plan check`), the agent image (`image build`), the egress proxy
> (checked by hand with the hidden `net up` / `net down`), Claude's
> token (`auth set-claude`) and the GitHub App (`auth set-github`). Running a plan comes in later tasks.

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
`4g memory`, `4 CPUs`; anything left out keeps the default (4h, 30
iterations, $20).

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
`/sandbox/out/hook.jsonl`. The rule table is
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

Until `run` exists, the network can be brought up by hand (hidden from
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
  src/aws/      the plan's AWS: line and endpoints (plan.rs), the assumer key
                in the Keychain via auth (store.rs), STS via the aws CLI
                and refresh (sts.rs)
lib/policy/     beagle-sandbox-policy: the PreToolUse hook (bin beagle-policy-hook)
  src/shell.rs  command line → simple commands (&&, ;, |, $( ), heredocs)
  src/rules.rs  one command → allow / refuse / stop; vcs.rs git+gh, aws.rs aws+curl
  tests/        table.rs (the rule table), hook.rs (the binary end to end)
deploy/         the agent image's Containerfile, and Containerfile.browser
  proxy/        the squid image's Containerfile and squid.conf template
  policy/       managed-settings.json (Claude Code, /etc/claude-code/)
  aws/          readonly-role.yaml: the CloudFormation stack (user + role, no IDs)
docs/design.md  the design and threat model
examples/       a filled plan
```
