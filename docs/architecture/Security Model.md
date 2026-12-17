---
title: Security Model
tags: [architecture, security]
created: 2026-12-17
updated: 2026-12-17
---

# Security Model

beagle runs AI coding agents on a developer's own Mac and exposes their
progress to a phone. Both are risky if done carelessly: an agent can be
talked into pushing or merging, and a server on a laptop can leak data.
This note collects the security rules that every tool follows, and links
to where each is enforced. Part of [[Architecture]]; back to [[Home]].

## The principles

1. **No secrets in the repo.** The repo is public. Secrets are named, never
   stored; examples use placeholders.
2. **Least privilege.** Each part gets only the access its job needs. The
   phone reads; agents get no GitHub write access unless a tool does the
   write itself on a user action.
3. **Hard layers outside the agent.** Rules an agent could talk its way
   around are backed by a layer it can't touch (a hook it doesn't control,
   a network it can't leave, a credential that can't do more).
4. **Local by default.** One listener, on the tailnet only. Everything else
   is files, Unix sockets and outbound calls.
5. **Fail safe and visible.** Checks warn with the fix; dangerous options
   need an explicit flag.

## 1. No secrets in the repo

- `scripts/check-affiliation.sh` blocks employer or client names, private
  hosts and work emails. Its patterns live **outside** the repo (listing
  them would be the leak) and come from a CI secret or a local file.
- `scripts/check-commit-email.sh` requires a GitHub noreply commit email.
- Docs and fixtures use neutral examples (`acme/widgets`,
  `my-mac.example-tailnet.ts.net`, placeholder key and team ids).
- CI and release secrets are described in [[Secrets and Signing]].

## 2. Secrets on the Mac

| Secret | Where it lives |
|---|---|
| serve pairing token | `serve.toml`, mode `0600`; on the phone, the iOS Keychain |
| APNs push key | The macOS Keychain, or a `0600` key file ([[Push Notifications]]) |
| Sandbox identities (Claude, GitHub, AWS) | The macOS Keychain ([[Keychain Storage]]) |
| Registered phones | `devices.json`, mode `0600` |

Secrets are passed on stdin or in a child's environment, never on a
command line. serve's token type never prints in debug output, and the
code never logs a token, key or device id. crew's audit log records
actions, never message bodies, prompts or secret values.

## 3. The phone and the server

[[beagle serve]] is the only thing that listens:

- Tailscale address only; every-interface binds need `--any-addr`.
- Real TLS; plain HTTP only on loopback.
- A 32-byte random bearer token, compared in constant time; rotating it
  logs out every phone.
- Read-only. The only writes are the phone's own push registration, the
  server-mode extend, and the feature switch, which runs the normal CLI
  command as a child.
- Exposure and firewall checks in `beagle doctor` ([[Tailscale and Networking]]).
- [[server-mode]] sessions are always timed (a default, and a hard
  maximum), so a Mac never stays awake and reachable by accident.

## 4. Agents and GitHub

Agents run with the user's account on the user's Mac. Text inside a PR
under review could try to make an agent approve, merge or push. Layers
that stop it:

```text
 agent child process
   ├─ env: GH_TOKEN = dummy, GH_CONFIG_DIR = empty dir,
   │       no git credential helpers, git over SSH refused   (agent_env::deny_github)
   ├─ Claude Code deny rules: gh, git push, security          (agent_env for
   │                                                          tandem/rca; claude_tools
   │                                                          for agent/crew)
   └─ git core.hooksPath ─▶ push guard hook                  (githook)
        agentd runs: no push to main
        crew leads:  no push to main, no force push, no branch delete
```

- **`agent_env::deny_github`** (`utils/src/agent_env.rs`) removes GitHub
  write access from tandem's and rca's agent children. Local git keeps
  working. Every GitHub write those tools make is done by the tool itself
  on a user action.
- **`claude_tools`** gives `beagle agent` and `beagle crew` one shared
  deny list. Deny rules win over allow rules in Claude Code.
- **`githook`** sees what git actually sends, however the command was
  spelled. Its policy is written into the hook file, not read from the
  session's environment (which the session controls). agentd's guard can
  be narrowed to some GitHub orgs in its own config.
- **crew** adds an authority check (some actions only the user may take),
  a kill switch (`beagle crew stop --all`), an append-only audit log, and
  a secret scan before brain notes are pushed.

**Known limit.** A process running as the user can still read the user's
keychain directly. The deny lists refuse those commands for Claude runs,
but only a real sandbox closes the path completely.

## 5. Sandbox isolation

[[sandbox]] runs an agent with nothing it could misuse. Summary of the
design (`sandbox/docs/design.md`):

| Risk | Hard layer |
|---|---|
| Touching the Mac | A Linux VM (podman), non-root user, read-only root filesystem, all capabilities dropped, only output folders mounted |
| Calling hosts it shouldn't | An internal network whose only exit is a logging squid proxy with a domain allowlist the user can change live |
| Changing cloud resources or reading cloud secrets | A read-only AWS role with explicit denies, short-lived credentials |
| Merging or pushing to main | A GitHub App token for one repo, rulesets that allow only `sandbox/**` branches and draft PRs |
| Editing its own guard rails | Policy hook and managed settings are root-owned in the image; limits live on the host |
| Running forever | Wall-clock, iteration and spend limits enforced by the host runner |

Prompt text and the in-container policy hook are a soft layer on top:
fast feedback so the agent rarely hits the hard wall.

## 6. Code-level rules

- `unsafe` code is forbidden workspace-wide; `unwrap`, `expect` and
  `panic` are denied ([[Workspace and Crates]], [[CODING_STANDARDS]]).
- Every child process runs under a timeout (`beagle_utils::process`), so
  nothing hangs on a stuck tool or a Keychain dialog.
- Updates verify the release's sha256 before an atomic swap.

## Related

- [[Keychain Storage]], [[Tailscale and Networking]], [[beagle serve]].
- [[agent]], [[crew]], [[sandbox]]: each tool's own rules.
- [[Secrets and Signing]]: secrets in CI and release.
