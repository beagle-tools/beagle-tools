//! The text of `beagle sandbox --help`.

/// `beagle sandbox --help`.
pub(crate) const HELP: &str = "\
beagle sandbox — run a Claude agent on one plan inside a locked container.

  beagle sandbox run <plan> [--detach] [--max-rounds <n>]
                                     run the plan in a new sandbox until its
                                     Done when holds or a limit stops it; exit
                                     0 done, 10 blocked_auth, 11
                                     critical_command, 12 budget, 13 timeout,
                                     14 no_progress, 15 agent_blocked, 16
                                     killed, 1 couldn't start. --detach: in
                                     tmux session beagle-sandbox-<id>.
                                     --scout-project <p> --scout-task <t>:
                                     log into that open scout task (a lead's)
                                     instead of a sandbox-<id> project; lines
                                     and links only, never its status
  beagle sandbox resume <id> [--plan <edited.md>] [--max-rounds <n>] [--detach]
                         [--scout-project <p> --scout-task <t>]
                                     continue a stopped run (not one that is
                                     running or ended done) as its next
                                     attempt: fresh credentials and
                                     containers, its checkpoint branch (from
                                     origin, or out/wip.bundle if never
                                     pushed). Rounds, spend and wall clock
                                     count across attempts; --plan applies an
                                     edited plan's Budget (same repo),
                                     --max-rounds allows n more rounds; the
                                     scout task is the run's unless given
  beagle sandbox                     (on a terminal) a live view of every
                                     run: enter details, n traffic, s stop,
                                     R resume, d/a block/allow, ? keys
  beagle sandbox ls                  every run: status, attempt, round,
                                     spend, reason
  beagle sandbox logs <id> [-f]      the runner's log (-f: until it ends)
  beagle sandbox stop <id>           end the round, tear down (killed)
  beagle sandbox doctor              podman, its machine, the images, tmux,
                                     Claude's token, the GitHub App and the
                                     AWS key (optional)
  beagle sandbox plan new <name>     write <name>.md, the plan template
  beagle sandbox plan check <file>   list missing, empty and placeholder
                                     sections; exit 1 if there are any
  beagle sandbox image build         build the agent image with podman,
                                     tagged beagle-sandbox:<version>
  beagle sandbox image build --browser
                                     also build beagle-sandbox-browser:<version>
                                     (Playwright + headless Chromium) on it
  beagle sandbox image build --toolchains <list>
                                     also build the image with exactly those
                                     toolchains (go, pnpm, python, rust,
                                     terraform; comma-separated), tagged by the
                                     set: --toolchains go,rust builds
                                     beagle-sandbox-go-rust:<version>; with
                                     --browser, beagle-sandbox-browser-go-rust
  beagle sandbox net <id> [--follow|--no-follow] [--json]
                                     a running sandbox's traffic: time, method,
                                     host, status, bytes, allowed/DENIED
                                     (follows by default on a terminal)
  beagle sandbox net <id> block <domain>
  beagle sandbox net <id> allow <domain>
                                     refuse / allow a domain right away, no
                                     restart; `.example.com` covers subdomains
  beagle sandbox net <id> rules      the sandbox's allow and block lists
  beagle sandbox auth set-claude     store Claude's token (from `claude
                                     setup-token`, read from stdin) in the
                                     Keychain
  beagle sandbox auth status         which credentials are stored (never
                                     prints them)
  beagle sandbox auth set-github --app-id <n> --installation-id <n> --key <file.pem>
                                     store the sandbox's GitHub App in the
                                     Keychain (sandbox/docs/github-setup.md);
                                     then delete the .pem
  beagle sandbox auth set-github-user <login> [--default]
                                     add a GitHub login runs may use instead of
                                     the App (its token from `gh auth token
                                     --user <login>`, checked with `gh api
                                     user`); a plan picks one with `as <login>`
                                     in ## Repo, else the default (the first
                                     added, or --default)
  beagle sandbox auth set-github-user --remove <login> | --clear
                                     drop one login, or all (back to the App)
  beagle sandbox auth set-aws        store the AWS assumer key, piped from `aws iam
                                     create-access-key` (sandbox/docs/aws-setup.md)
  beagle sandbox auth aws [--region <r>] [--profile <name>] <aws args…>
                                     run one aws command as the read-only role,
                                     or with --profile as that SSO profile's
                                     current login (as a `via profile` plan)
  beagle sandbox auth check-github <owner/repo> [--as <login>] [-- <command> …]
                                     mint a token for that repo only and show
                                     what it can do; with a command, run it
                                     with the sandbox's git/gh credentials
                                     (only from an HTTPS clone of that repo);
                                     --as checks a stored login other than the
                                     default
  beagle sandbox version

A plan is Markdown: TOML frontmatter (`title`; `browser = true` to run
in the browser image; `toolchains = [\"go\", \"rust\"]` (any of go,
pnpm, python, rust, terraform) to run in the image with those) between
`+++` lines, then
these `##` sections, each filled in: Goal, Repo, Context, Done when, May,
May not, Stop when, PRs, Network, Budget. The template puts a one-line
example in each, inside <…>; `plan check` fails until every one is
replaced. The design:
sandbox/docs/design.md; a filled plan: sandbox/examples/plan.md.

`image build` needs podman with its machine running (`podman machine
start`). The image (sandbox/deploy/Containerfile) runs as user `agent`,
has no sudo and no credentials; the runner sets the proxy at run time.
";
