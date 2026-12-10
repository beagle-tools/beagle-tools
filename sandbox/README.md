# sandbox

> **Status: in progress.** Built so far: the plan file (`plan new`,
> `plan check`) and the agent image (`image build`). Running a plan comes
> in later tasks.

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
when without a checklist item, and a PRs line that isn't `NN-slug: …` in
order.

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
```

A filled plan: [`examples/plan.md`](examples/plan.md). The whole design
(containers, network, identities, stop reasons, checkpoints):
[`docs/design.md`](docs/design.md).

## Layout

```text
tui/            the beagle-sandbox crate (lib `sandbox`), CLI only
  src/lib.rs    ABOUT, run, help; plan new / plan check
  src/cli.rs    arguments → Command (pure)
  src/image.rs  image build: the embedded Containerfiles, podman behind a trait
  src/plan/     the template (mod.rs), splitting (parse.rs), check.rs, tests
deploy/         the agent image's Containerfile, and Containerfile.browser
docs/design.md  the design and threat model
examples/       a filled plan
```
