---
title: Tailscale and Networking
tags: [architecture, networking, tailscale, security]
created: 2026-12-17
updated: 2026-12-17
---

# Tailscale and Networking

beagle opens exactly one network listener on purpose: [[beagle serve]],
and only on the Mac's Tailscale address. Everything else talks over local
files and Unix sockets, or calls out. This note maps what listens where,
who can reach it, and why. Part of [[Architecture]]; back to [[Home]].

## Why Tailscale

The phone needs to reach the Mac from anywhere, but the Mac should not be
reachable from the internet or the café Wi-Fi. Tailscale gives both:

- a private network (the "tailnet") of the user's own devices, with
  WireGuard encryption between them;
- a stable **MagicDNS** name for the Mac;
- a real TLS certificate for that name (`tailscale cert`), so iOS needs no
  security exceptions.

beagle doesn't configure Tailscale. It asks it two questions through the
`tailscale` CLI, each one bounded by a timeout
(`beagle/serve/src/tailscale.rs`): the Mac's tailnet IPv4 (`tailscale ip
-4`) and its MagicDNS name (`tailscale status --json`).

## What listens where

```text
 Mac
 ├─ <tailnet IPv4>:<port> TCP, TLS  beagle serve        ◀── iPhone on the same tailnet
 ├─ Unix socket (state dir)         rca daemon control  ◀── rca TUI / desktop app (same user)
 ├─ files + SQLite                  agentd, scout, crew… ◀── UIs read them directly
 └─ podman VM (sandbox runs)
      └─ sbx-<id>-net (--internal) ─▶ squid proxy ─▶ allowlisted hosts only
```

| Listener | Address | Who can reach it | Defined in |
|---|---|---|---|
| `beagle serve` | The Tailscale IPv4, on serve's configured port (`port` in serve.toml, or `--port`; the default is in `beagle/serve/src/config.rs`) | Devices on the tailnet with the token | `beagle/serve/src/run.rs`, `config.rs` |
| rca daemon control socket | A Unix socket in beagle's state dir | Processes running as the user | `rca/tui/src/agentd/paths.rs` |
| Sandbox egress proxy | Inside the podman network only | That sandbox's agent container | `sandbox/deploy/proxy/` |

agentd has no listener: it is driven through its state database and
tmux, and UIs read its files.

## serve's guard rails

- **Bind to the Tailscale IP by default**, never every interface.
  `0.0.0.0` / `::` is refused unless `--any-addr` is passed.
- **TLS always**, except `--no-tls` on loopback for local testing; on any
  other address it is refused, because the token would travel in clear
  text.
- **Bearer token** on every route except `/v1/health`.
- **Bounded connections**: a cap on open connections and a deadline for
  each, so slow or half-open clients can't exhaust it.

## The macOS firewall

The macOS application firewall allows incoming connections **per
program**, by path and signature. An ad-hoc signed `beagle` is a new
program after every upgrade (each Homebrew version lives in its own
folder). Until someone clicks Allow, the firewall silently drops every
connection: serve listens, the phone times out.

`beagle doctor` and `beagle server-mode on` read the firewall's state
(read-only, no root) and say when serve's binary has no entry, is blocked,
or when stale entries for deleted versions are left
(`utils/src/firewall.rs`). The fix is always the macOS prompt: adding an
entry from the command line needs root and is refused on managed Macs.

## Exposure checks

`beagle doctor` (and `server-mode on`) also warn about anything that
answers beyond this Mac and its tailnet (`utils/src/exposure.rs`):

- Remote Login (sshd) that accepts passwords;
- a TCP listener on every interface or a LAN address (anything other than
  loopback and Tailscale's address ranges);
- firewall stealth mode off;
- Screen Sharing or Remote Management on;
- a serve pairing token older than the rotation limit.

Each is a warning that names its fix, never an error. On a Mac managed by
MDM, firewall and remote-management warnings say to ask IT instead.

## Outbound calls

| From | To | Why |
|---|---|---|
| serve's push thread | Apple's APNs hosts (HTTP/2, port 443) | [[Push Notifications]] |
| `beagle update` | GitHub releases (through `curl`) | [[Install and Update]] |
| tools using `gh` | GitHub API | PR state, reviews |
| agents (Claude, Codex, …) | their providers | The agents' own work |
| sandbox containers | Only through the squid proxy's allowlist | [[sandbox]] |

## Related

- [[beagle serve]]: the listener in detail.
- [[Security Model]]: the threat model across tools.
- [[multi-mac]]: one phone paired with several Macs on one tailnet.
