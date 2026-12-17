# Beagle for iPhone

Your beagle tools, off the leash: one read-only iPhone app for every beagle
tool, live from your Mac. It opens on a home screen of tools:
[Scout](../scout/README.md) (your projects, their tasks and the project log),
Rex (agent pushes from terminal sessions) and Agent (agentd's jobs drawn as
workflows, their runs, each run's step chain, write-up and log), Tandem
(the review queue, each PR's verdict, summary and local comments; read-only)
and Sandbox (each `beagle sandbox` run's status, checkpoint, PR stack and
recent proxy traffic; read-only), Recap (each PR recap's write-up and
diagrams, diff and comment threads with their agent reviews; read-only),
Standup (the latest report's overview, tickets and diagrams, older reports a
tap away; read-only) and RCA (each root-cause analysis's sections, diagrams,
tickets and PRs; read-only). The app never reads files itself; it asks
[`beagle serve`](../beagle/serve/README.md) on your Mac over HTTPS
([`docs/serve-api.md`](../docs/serve-api.md)).

```text
iPhone (this app) ──HTTPS + token, over Tailscale──▶ beagle serve (your Mac) ──▶ each tool's store
```

It sits at the repo root, not inside a tool, because it is the app for every
tool ([`docs/LAYOUT.md`](../docs/LAYOUT.md), rule 9).

## What you need

- A Mac with Xcode 16 or newer, and a paid Apple Developer Program team.
  The committed `Beagle.entitlements` turns on Push Notifications and
  Communication Notifications, and as far as we know a free personal team
  can't sign either, so it can't build the app as committed.
- An iPhone on iOS 17 or newer.
- [Tailscale](https://tailscale.com) on the Mac and the phone, signed in to
  the same tailnet, with MagicDNS and HTTPS Certificates on.
- `beagle` on the Mac (`brew install beagle-tools/tap/beagle`,
  [`beagle/README.md`](../beagle/README.md)).

## Install on your iPhone

There is no App Store or TestFlight build: you build it from Xcode onto your
own phone with your Apple developer account.

1. Open `ios/Beagle.xcodeproj` in Xcode. It links BeagleKit from
   `../utils/swift` as a local package, so open it from a full checkout.
2. Pick your **Team** on *both* targets: select **Beagle** →
   **Signing & Capabilities** → **Team**, then the same for
   **BeagleNotificationService** (the extension that shows each push with
   its tool's icon, embedded in the app). Signing is automatic; the repo
   never stores a team ID, so Xcode keeps your choice locally. If the bundle
   ID `dev.beagletools.beagle` is taken for your team, change it on both
   targets, keeping the extension's as the app's plus `.NotificationService`
   (for example `com.example.beagle` and
   `com.example.beagle.NotificationService`). Don't commit either.
3. Plug in the phone (or pair it over Wi-Fi), pick it as the run destination,
   and press Run. The first time, turn on Developer Mode if iOS asks, and
   trust the developer profile on the phone (Settings → General → VPN &
   Device Management).

The app was called Scout (bundle ID `dev.beagletools.scout`) before it became
Beagle. The new bundle ID installs as a separate app: delete the old Scout app
from the phone and pair Beagle once.

**Just want to look around?** Run it in the Simulator with the launch
argument `-demo-server` (Product → Scheme → Edit Scheme → Run → Arguments;
Debug builds only). It pairs with a fake `beagle serve` built into the app,
with neutral example data, so no Mac setup is needed.

## Pair it with your Mac

1. Set up `beagle serve` on the Mac: a Tailscale certificate, a token, and
   the background service. The steps are in
   [`beagle/serve/README.md`](../beagle/serve/README.md#set-it-up); the short
   version is `beagle serve pair` (makes the token, prints the
   `tailscale cert` command to run), that `tailscale cert` command, then
   `beagle serve install`. Tailscale must be on, on the phone too.
2. On the Mac: `beagle serve pair`. It shows a QR code.
3. In the app: the gear on the home screen → **Pair with your Mac** → **Scan
   the QR code**. Or scan it with the iPhone Camera app, which offers to open
   it in Beagle; or paste the `beagle://pair?…` link, or type the server
   (`https://my-mac.example-tailnet.ts.net:<port>`, with serve's configured
   port: `beagle serve pair` prints the full address) and the token, then tap
   **Pair**.

The app checks the server answers and accepts the token before saving
anything, so `beagle serve` must be running when you pair. The token is kept
in the iOS Keychain (this device only). `beagle serve pair --rotate` on the
Mac logs every phone out; pair again afterwards.

### More than one Mac

Pair as many Macs as you like: run `beagle serve pair` on each and scan its
code (home's Mac menu → **Add a Mac…**, or the gear → **Add a Mac**). Pairing
a Mac you already have (a new address, or after `--rotate`) updates it rather
than adding another.

- **The Mac menu**, top left on home, picks which Mac you are looking at.
  Tools, features, notification settings, server mode and every screen
  follow it.
- **The gear → Macs** lists them. Each opens a screen with a **Name** (shown
  in the menu and on that Mac's notifications; blank uses the Mac's own
  name), its address and whether it answers, **Pair again**, and **Remove**,
  which tells that Mac to stop pushing to the phone, then forgets its token.
- **Notifications** come from every paired Mac. Each one starts with the
  Mac's name ("Studio · rate-limit-the-api"), and tapping it switches to that
  Mac before opening the screen. Names need `beagle serve` from a release
  with multi-Mac support on that Mac; an older one still works, unnamed.

Upgrading the app keeps the Mac you had paired. The design is
[`docs/multi-mac.md`](../docs/multi-mac.md).

## Push notifications

Push works end to end. Give `beagle serve` an APNs key on the Mac
(`beagle serve push setup …` or `beagle serve secrets sync`,
[`beagle/serve/README.md`](../beagle/serve/README.md#push-notifications)),
then in the app: the gear → **Notifications** → **Turn on notifications**.
The app registers with every paired Mac, and each tool that pushes (scout, Rex,
agent, rca, server mode, and more as they join) gets its own switches per
kind of event. **Send a test notification** checks the whole path. Tapping
a push opens its screen. The design is
[`docs/serve-push.md`](../docs/serve-push.md).

## Turning tools off

Which tools are on is your Mac's choice, kept in one list there
([`beagle/README.md`](../beagle/README.md#feature-switches)). The home
screen shows only the tools that are on. Change the list from the phone:
the gear → **Features**.

- One switch per tool the Mac lists. Crew is marked "Mac only" (it has no
  screens here); Server and Server mode are always on and have no switch.
- **Turning off** first asks the Mac what would stop (its daemons, hooks,
  skills) and shows it; **Turn off** goes ahead. If the tool still has work
  running (an agent run, a sandbox run, a crew session), the Mac says so;
  **Turn off anyway** lets that work finish and turns it off. A tool another
  one needs (scout, while crew is on) can't be turned off alone: the
  message says what to do.
- **Turning on** is immediate, and turns on what it needs too (crew turns
  scout on).
- A switch can take a few minutes while the Mac runs each step. Nothing is
  ever deleted, on the Mac or the phone.
- The list refreshes at launch, when the app comes to the front, and when
  you pull down on the home screen, so a change made on the Mac
  (`beagle features off rca`) shows up there. While the Mac can't be
  reached, the switches show the last list and can't be changed.
- A link or notification for a tool that is off opens the home screen with
  "RCA is off on your Mac" and a way to Features. A screen that was open
  when its tool went off shows "Turned off on your Mac" with **Turn on**.
- Notifications for an off tool stop, and it leaves Settings →
  Notifications; your choices for it are kept for when it is on again.

A Mac whose `beagle` predates feature switches has every tool on; the
Features screen says to update `beagle`. In the Simulator,
`-demo-server -demo-features-off rex,rca` starts with those tools off.

## Opening Rex from the Rex screen

Tapping a session on the Rex screen opens the Rex app. iOS won't let
Beagle open `rex://` itself (Safari can), so the tap runs a shortcut
instead. Make it once on the phone:

1. Shortcuts → **+** → **Search Actions** → **Open App**.
2. Tap **App** and pick **Rex**.
3. Name the shortcut exactly **Open Rex**, then **Done**.

Rex has no link to a session, so it opens on the session it was last on.
Without the shortcut, the tap shows "Couldn't open Shortcuts".

## Troubleshooting

The app's own error messages say what to check; the common ones:

| The app says | Fix |
|---|---|
| "Can't find your Mac. Is Tailscale connected on this phone?" | Turn Tailscale on, on the phone; same tailnet as the Mac. |
| "Your Mac refused the connection. Is `beagle serve` running?" | `beagle serve status` on the Mac; `beagle serve install` to (re)start it. |
| "Your Mac didn't answer in time…" | The Mac is asleep, or Tailscale or `beagle serve` is off there. |
| "The Mac's HTTPS certificate isn't trusted or has expired…" | Certificates from `tailscale cert` last 90 days: make a new one and re-run `beagle serve install` ([`beagle/serve/README.md`](../beagle/serve/README.md#troubleshooting)). |
| "Your Mac rejected this phone's token…" | The token was rotated: `beagle serve pair` on the Mac, then pair again. |
| "The server address must start with https://." | Type the `https://` URL `beagle serve pair` prints, not an IP. |
| "Turned off on your Mac", or a tool is missing from the home screen | It was turned off: **Turn on**, the gear → Features, or `beagle features on <tool>` on the Mac. |
| Xcode: signing or provisioning errors | Pick a paid Team under Signing & Capabilities on both targets (Beagle and BeagleNotificationService); change both bundle IDs locally if they're taken. Never commit either. |

## App icon

`Beagle/Assets.xcassets/AppIcon.appiconset/AppIcon.png` is the Beagle desktop
app's icon ([`rca/desktop/app-icon.png`](../rca/desktop/app-icon.png), part of
this repo under its [LICENSE](../LICENSE)), made full-bleed for iOS: the cream
rounded square is filled out to a 1024×1024 opaque square with no baked-in
corners (iOS rounds them), and the dog keeps the size and position it has on
the desktop icon. There is one universal image, and iOS derives the dark and
tinted versions from it. A hand-made dark variant would need the dog cut out of
its cream background, and its chest has no outline to cut along. When the
desktop icon changes, redo it the same way: crop the dog with a cream margin,
scale it by 1024 / 824 (the square's width), and paste it at the same spot on
a `#F5EBD4` square.

## Develop

```sh
make check-ios                      # what CI runs: lint, tests, coverage, docs, analyzer, release build
IOS_SIMULATOR="iPhone 17" make check-ios   # pick the simulator
xcrun swift-format format -i -r --configuration standards/swift/swift-format.json ios utils/swift  # fix formatting
```

The project uses Xcode's synchronized folders: any `.swift` file you add under
`Beagle/`, `BeagleTests/` or `BeagleUITests/` is part of that target, with no
project-file change. A tool's screens go in `Beagle/Tools/<Tool>/` and are
listed in `Beagle/Tools/Tools.swift`. See [`AGENTS.md`](AGENTS.md) for the
code layout.

## For agents

Read [`AGENTS.md`](AGENTS.md) before changing the app. Run UI work against
the in-app demo server (`-demo-server`), not a real Mac. Never commit a
`DEVELOPMENT_TEAM`, a provisioning profile, a bundle-ID override, a real
tailnet name or a token: `make standards` fails the signing ones, and the
rest leak personal data. Fixtures come from a real `beagle serve` over a
neutral throwaway store (AGENTS.md, "Refreshing fixtures").
