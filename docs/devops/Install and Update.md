---
title: Install and Update
tags: [devops, install, update, macos]
created: 2026-12-17
updated: 2026-12-17
---

# Install and Update

This is the user's end of the pipeline: how a release from
[[Release Pipeline]] lands on a Mac and how it is kept current. Hub:
[[DevOps]]. Home: [[Home]].

For first-time machine setup (every tool, step by step) see
[[GETTING_STARTED]]. For building from source see [[DEVELOPMENT]].

## Ways to install `beagle`

| Method | Command | Updates with |
| --- | --- | --- |
| Homebrew (recommended) | `brew install beagle-tools/tap/beagle` | `brew upgrade beagle-tools/tap/beagle` or `beagle update` |
| Release tarball | download `beagle-cli-<target>.tar.gz` from the `beagle-cli-latest` release, unpack onto PATH | `beagle update` |
| From source | `cargo install --locked --path beagle` | rebuild; `beagle update` prints the command |

After the first install, run `beagle setup` once. It installs each tool's
agent skills, scout's hooks and stores, asking per step.

## How `beagle` knows how it was installed

`beagle/src/selfupdate/install_kind.rs` classifies the running binary:

```
 built with BEAGLE_RELEASE_TARGET set?   (only release CI sets it)
   no  --> Source      ("source build" in `beagle version`)
   yes --> resolved path has a Cellar or .linuxbrew component?
             yes --> Homebrew
             no  --> Release (a tarball unpacked by hand)
```

`beagle version` prints the version and this kind, for example
`beagle 1.2.3 (aarch64-apple-darwin, Homebrew)`.

## What `beagle update` does

```
 beagle update [--version X.Y.Z] [--check]
   |
   +-- Homebrew --> runs `brew upgrade beagle-tools/tap/beagle`
   |                (refuses --version: brew installs the formula's version)
   |
   +-- Release  --> list beagle-cli-v* releases on GitHub
   |                download beagle-cli-<target>.tar.gz + .sha256
   |                verify sha256, atomic same-directory rename
   |                (also swaps beagle-agentd if it sits beside beagle)
   |
   +-- Source   --> prints the cargo command to rebuild
   |                (--version installs that release binary over it)
   v
 after a successful update or brew upgrade:
   restart services onto the new binary
   offer `beagle setup --only rca-skills,scout-skills,crew-skills`
```

The service restart is explained in [[Services on Upgrade]].

- `--check` prints installed and latest versions and changes nothing.
- `--version` can go **down** as well as up.
- `beagle version list` shows the available versions in a picker.
- It only lists `beagle-cli-v*` tags, so the deprecated standalone rca
  binary (also named `beagle`) is never offered.
- Tools inside `beagle` never update themselves; `beagle rca update` and
  `beagle tandem update` are usage errors that name `beagle update`.

The download, verify and swap code is shared in `utils/src/update/`. It
shells out to `curl`, `shasum` and `tar` instead of linking an HTTP stack.

## Desktop apps

The desktop apps (Tandem, Beagle, Agentdesk) install from casks:

```sh
brew install --cask beagle-tools/tap/beagle-tandem
brew install --cask beagle-tools/tap/beagle-rca-desktop
brew install --cask beagle-tools/tap/beagle-agentdesk
```

After that they update themselves. Each app's Tauri updater polls
`beagle-<app>-latest/latest.json`, verifies the bundle against the
updater public key in its `tauri.conf.json`, and installs from the in-app
**Update** button. The in-app version list allows rolling back. See
[[RELEASING]] ("In-app updates").

## What macOS does after an update

Release binaries are currently **ad-hoc signed** (no Developer ID; see
[[Secrets and Signing]]). To macOS, an ad-hoc signature is the build's
hash, so every release is a brand-new program. Two systems remember
programs that way:

| macOS feature | Effect after an update | How beagle copes |
| --- | --- | --- |
| Application firewall | Incoming connections to the new binary are silently dropped until someone clicks **Allow** on the prompt. Homebrew also moves the binary to a new Cellar path each version. | `beagle doctor` and `beagle server-mode` check the firewall for `beagle serve` (`utils/src/firewall.rs`) and name the fix. |
| Keychain | Items created through the Security framework are bound to the build that made them; the next build gets a dialog or an auth error. | Secrets are read and written through Apple's `/usr/bin/security` tool, which stays the same signed program across beagle updates, so reads never prompt (`utils/src/keychain.rs`). See [[Keychain Storage]]. |

Once releases are Developer ID signed with a fixed identifier, both
problems go away: the firewall and the Keychain trust "this identifier,
signed by this team", which is the same in every release.

## Troubleshooting

| Symptom | Likely cause |
| --- | --- |
| Phone cannot reach `beagle serve` after an upgrade | The firewall has not allowed the new binary yet. Run `beagle doctor`. |
| `beagle update` says Homebrew owns it | Use `brew upgrade`, or install a tarball to pin a version. |
| `beagle version` says "source build" | Built from a checkout; it will not self-update. |
| agentd still runs the old version | It moves within a minute; `beagle agent daemon restart` does it now. |
| Two `beagle` binaries | The deprecated `beagle-rca` formula is installed too. `brew uninstall beagle-rca`. |

## Related

- [[Services on Upgrade]]: the restart handoff in detail.
- [[Homebrew Tap]]: what the formulas contain.
- [[The beagle Binary]], [[Background Services]], [[beagle serve]].
- [[Tailscale and Networking]]: why the firewall matters for the phone.
