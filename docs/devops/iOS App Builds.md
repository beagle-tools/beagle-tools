---
title: iOS App Builds
tags: [devops, ios, ci]
created: 2026-12-17
updated: 2026-12-17
---

# iOS App Builds

The Beagle iPhone app (`ios/`) is a read-only window onto the tools
running on your Mac, through `beagle serve`. Unlike everything else in the
repo, it is **not released** by the pipeline: CI checks it, and each user
builds and installs it from Xcode. Hub: [[DevOps]]. Home: [[Home]].

What the app does is in [[iOS App]]; how it talks to the Mac is in
[[beagle serve]] and [[serve-api]].

## Where it fits

```
 change under ios/ or utils/swift/
        |
        v
 CI `ios` job (macOS runner)  --> part of `gate`
        |
        v
 merge to main  --> no release, no tag, no App Store / TestFlight
        |
        v
 each user: git pull, open ios/Beagle.xcodeproj, Run onto their phone
```

## CI: the `ios` job

The job runs `scripts/ci/ios.sh` twice: once for `utils/swift`
(BeagleKit, the shared Swift package) and once for `ios` (the app).
`make check-ios` runs the same thing locally on a Mac with Xcode.

For each target it does:

1. `swift-format lint --strict` with `standards/swift/swift-format.json`;
2. picks an iPhone simulator (`$IOS_SIMULATOR`, or the first iPhone of the
   newest runtime) and boots it;
3. for the package: tests with code coverage, a coverage floor from
   `standards/swift/coverage.json`, and DocC with warnings as errors;
4. for the app: unit tests, then UI tests with one retry per failing test;
5. the static analyzer (warnings fail);
6. an **unsigned** Release build for the simulator.

The runner image and the Xcode version are pinned in `ci.yml` (via
`runs-on` and `DEVELOPER_DIR`) so the compiler cannot change under the
build. Local machines may run a newer Xcode; the code must build on both.
Bump the pin deliberately, image and Xcode together.

The job only runs when iOS paths change, because macOS runners are scarce
(see [[Change Detection]] and [[Release Retry and Runner Capacity]]).

## Installing on a phone

There is no distributed build. Requirements and steps are in `ios/README.md`;
in short:

- a Mac with Xcode and a **paid** Apple Developer Program team (the app's
  entitlements include push and communication notifications, which a free
  team cannot sign);
- an iPhone on a supported iOS version;
- Tailscale on both devices, and `beagle` on the Mac.

Steps:

1. Open `ios/Beagle.xcodeproj` from a full checkout (it links BeagleKit
   from `../utils/swift` as a local package).
2. Choose your Team on **both** targets: the app and the
   `BeagleNotificationService` extension. The repo never stores a team ID.
   If the default bundle ID is taken for your team, change it on both
   targets (the extension's is the app's plus `.NotificationService`) and do
   not commit that change.
3. Pick the phone as the run destination and press Run. Enable Developer
   Mode and trust the profile on the phone the first time.
4. Pair: `beagle serve pair` on the Mac, then scan its QR code in the app.

To look around without a Mac, run it in the Simulator with the
`-demo-server` launch argument (Debug builds only); it uses a fake server
with neutral example data.

## Updating the app

Pull `main` and press Run again. The phone keeps its paired Macs across
upgrades. Because the app and `beagle serve` are versioned separately,
newer app features can need a newer `beagle` on the Mac; older servers
keep working with reduced features (for example unnamed Macs). See
[[multi-mac]] and [[Push Notifications]].

## Related

- [[iOS App]], [[beagle serve]], [[serve-push]].
- [[CI Pipeline]], [[Known CI Flakes]].
