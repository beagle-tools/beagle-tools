---
title: iOS App
tags: [tools, ios]
created: 2026-12-17
updated: 2026-12-17
---

# iOS App (Beagle for iPhone)

The Beagle iPhone app: one read-only app for every beagle tool, live from
your Mac. Part of [[Tools]]; back to [[Home]].

## What it is and why it exists

Agents keep working after you walk away from the Mac. The app lets you check
on them, and get told when something needs you, from your phone. It opens
on a home screen of tools; each tool with screens shows its data the way its
TUI does.

The app **never reads files itself**. It asks [[beagle serve]] on your Mac
over HTTPS, reached over Tailscale, with a token from pairing:

```text
iPhone (Beagle) ──HTTPS + token, over Tailscale──▶ beagle serve (Mac) ──▶ each tool's store
        ▲                                                │
        └──── APNs push ◀── serve follows events/<tool>.jsonl
```

It lives at `ios/` at the repo root, not inside a tool, because it is the
app for every tool (rule 9 in [[LAYOUT]]). It is SwiftUI (iOS 17+), with no
third-party dependencies; shared code (API client, pairing, push, UI
pieces) is the **BeagleKit** Swift package in `utils/swift`
([[Shared Utils]]).

## The tools on the home screen

| Screen | Shows | Tool note |
|---|---|---|
| Scout | Projects, their tasks, plan and log; a task's body and outcome | [[scout]] |
| Rex | Terminal sessions in the Rex app that are done or need you | (not a beagle tool) |
| Agent | agentd's jobs as workflow trees, runs, step chains, write-ups, logs | [[agent]] |
| Tandem | The review queue by stage; each PR's verdict, summary, comments | [[tandem]] |
| Sandbox | Each run's status, checkpoint, PR stack, recent proxy traffic | [[sandbox]] |
| Recap | Each recap's write-up, diagrams, diff and comment threads | [[recap]] |
| Standup | The latest report's overview, tickets and diagrams; older reports | [[standup]] |
| RCA | Each RCA's sections, diagrams, tickets and PRs | [[rca]] |

All are read-only. [[crew]] has no screens (its feature switch is marked
"Mac only"). Home also shows a **server mode** card whose timer can extend
the session ([[server-mode]]). **Rex** is a separate terminal app; its
sessions reach the phone through `beagle events emit` hooks rather than a
beagle tool ([[serve-push]], section "Rex").

The list and order of screens is `ios/Beagle/Tools/Tools.swift`; each
tool's screens are in `ios/Beagle/Tools/<Tool>/`.

## Install, pair, and more than one Mac

- **No App Store or TestFlight build.** You build it from Xcode onto your
  own phone with a paid Apple Developer team (push entitlements need one).
  The repo never stores a team ID or provisioning profile; pick your team
  locally on both targets. CI builds it too: [[iOS App Builds]].
- **Pairing**: `beagle serve pair` on the Mac shows a QR code; scan it in
  the app (or with the Camera app, or paste the `beagle://pair?…` link).
  The token lives in the iOS Keychain on this device only.
- **Several Macs**: pair each one; the Mac menu (top left of home) picks
  which you're looking at, and every notification is prefixed with its
  Mac's name ([[multi-mac]]).
- **Demo mode**: in the Simulator, the launch argument `-demo-server` pairs
  with a fake in-app server with neutral data. UI work and screenshots use
  it.

Setup of the Mac side (Tailscale cert, token, background service) is in
[[beagle serve]] and `beagle/serve/README.md`; see also
[[Tailscale and Networking]].

## Push notifications

With an APNs key configured on the Mac (`beagle serve push setup` or
`beagle serve secrets sync`), turn notifications on in the app
(gear → Notifications). The app registers with every paired Mac, and each
pushing tool gets its own per-kind switches. A **notification service
extension** (`BeagleNotificationService`) draws each push with its tool's
icon. Tapping a push follows its `beagle://<tool>/…` link to the right
screen.

| Tool | Kinds |
|---|---|
| [[scout]] | blocked, project started/done, task started/done/paused |
| [[agent]] | run failed or timed out |
| [[rca]] | fix PR opened, agent gave up |
| [[tandem]] | review ready, LGTM, failed |
| [[recap]] | PR merged/closed, new comments, recap ready |
| [[standup]] | standup ready |
| [[sandbox]] | blocked, done, failed, started (off by default) |
| server mode | ending soon (tap to extend), stopped, not ready |
| Rex | session events sent by Rex hooks |

Design and contracts: [[Push Notifications]], [[serve-push]].

## Feature switches from the phone

Gear → **Features** shows a switch per tool the Mac lists and drives
`beagle features` on the Mac through `beagle serve`. Turning a tool off
first shows a dry run of what would stop (daemons, hooks, skills), and warns
when work is still running. Home shows only tools that are on; an off tool's
pushes stop. Nothing is ever deleted. See [[The beagle Binary]].

## Deeper docs in the repo

- `ios/README.md`: requirements, install, pairing, multi-Mac, push,
  feature switches, troubleshooting, app icon.
- `ios/AGENTS.md`: code layout, adding a tool's screens, fixtures and the
  end-to-end test, rules (never commit a team ID, tailnet name or token).
- `utils/README.md`: BeagleKit.
- [[serve-api]]: every endpoint the screens call.
