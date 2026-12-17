# AGENTS.md — the Beagle iPhone app (`ios/`)

Read the root [`AGENTS.md`](../AGENTS.md) and
[`docs/CODING_STANDARDS.md`](../docs/CODING_STANDARDS.md) first. The
API this app reads is [`docs/serve-api.md`](../docs/serve-api.md); it is
the contract, and the app never reads a tool's store directly.

## What it is

One SwiftUI app (iOS 17+, Swift 6, main-actor by default) for every beagle
tool, read-only. It opens on a home screen of tools; each tool with screens
shows its data the way its TUI does (Scout, Rex, Agent, Tandem, Sandbox, Recap, Standup, RCA).
No third-party dependencies. It lives at the repo root, not in
a tool folder: it is the app for every tool (`docs/LAYOUT.md`, rule 9).

## Layout

```text
Beagle.xcodeproj/   plain Xcode project; synchronized folders, so files need no project edits;
                    links BeagleKit (../utils/swift) as a local package
  xcshareddata/xcschemes/Beagle.xcscheme   the shared scheme CI tests (unit + UI)
Beagle.entitlements Push Notifications (aps-environment development) and Communication
                    Notifications; no team ID
Beagle-Info.plist   merged into the generated Info.plist: only the beagle:// URL scheme
Beagle/             the app target
  BeagleApp.swift   @main entry; hands AppDelegate's Pairing, Push and OpenedLinks to RootView
  AppDelegate.swift makes the Pairing (Keychain service dev.beagletools.beagle) and Push
                    (docs/serve-push.md); takes the APNs token, shows foreground banners, and
                    turns a tapped notification's `beagle.link` into a link RootView opens;
                    `-ui-testing` swaps in a throwaway Keychain + defaults
  RootView.swift    the one NavigationStack (home → a tool's screens, or Settings); a tool's
                    link (beagle://scout/projects/<id>/tasks/<task>) opens through
                    Tools.path, which asks the tool's `routes`; beagle://server-mode/extend
                    opens home with server mode's extend sheet; other beagle:// links
                    (pairing) open PairView
  SettingsView.swift  Macs (MacsSection: a row per paired Mac → BeagleUI's MacDetailView),
                    Features, Notifications (BeagleUI's NotificationSettingsSection) and
                    the app version
  Features/         Settings → Features: FeaturesView (a switch per tool the Mac lists, from
                    BeagleUI's FeatureStore; crew is "Mac only", core tools a footnote; off runs a
                    dry run first, `409 feature_busy` offers Turn off anyway) and
                    FeatureConfirmSheet (the dry run's steps, then Turn off)
  Home/             Tool (one tool on the home screen) and HomeView (BeagleUI's ServerModeSection,
                    whose timer opens the extend sheet, the tools that are on + Settings; a
                    banner when a link opened an off tool); MachineMenu (top left: which
                    paired Mac the app shows, Add a Mac, Manage Macs) and MacsSection
  Tools/Tools.swift every tool the home screen lists, in order
  Tools/Scout/      scout: ScoutTool (its home-screen entry and ScoutRoot, which declares
                    its routes), API/ (models + endpoints, `extension BeagleAPI`), the
                    screens ProjectListView → ProjectView (Tasks · Project · Log) →
                    TaskView (Task · Outcome), StatusViews (the TUI's glyphs and colours)
  Tools/Rex/        rex: RexTool (beagle://rex/sessions/<id> → the list with that session
                    highlighted; any other rex link → the list), API/ (GET /v1/rex/sessions),
                    RexSessionListView (one row per session that is done or
                    needs you), RexOpener (a tap runs the "Open Rex" shortcut;
                    Beagle can't open rex:// itself)
  Tools/Agent/      agent (agentd): AgentTool (beagle://agent/runs/<id>[/log]), API/ (GET /v1/agent…),
                    JobListView (daemon banner; jobs by project, each drawn as its workflow tree)
                    → JobRunsView (workflow runs grouped by parent_run_id) / AllRunsView →
                    RunDetailView (facts, the chain as a tree, write-up, events) → RunLogView;
                    Workflow.swift holds the pure tree/grouping helpers the tests cover
  Tools/Tandem/     tandem (read-only): TandemTool (beagle://tandem/<owner>/<repo>/<n> → that PR;
                    any other tandem link → the queue), API/ (GET /v1/tandem/queue and
                    /v1/tandem/prs/…), TandemQueueView (PRs by stage) → TandemPRView (verdict,
                    summary, comments in TandemCommentView), TandemStyle (the TUI's words and colours)
  Tools/Sandbox/    sandbox (read-only): SandboxTool (beagle://sandbox/<id> → that run; any other
                    sandbox link → the list), API/ (GET /v1/sandbox and /v1/sandbox/{id}),
                    SandboxListView (live, then ended runs) → SandboxRunView (status, checkpoint,
                    PRs that open on GitHub, recent proxy traffic; its scout project opens in
                    Scout's screens), SandboxStyle (the TUI's statuses, words and colours)
  Tools/Recap/      recap (read-only): RecapTool (beagle://recap/<id> → that recap; any other
                    recap link → the list), API/ (GET /v1/recap, /v1/recap/{id}, …/diff,
                    …/comments), RecapListView (by state; archived toggle) → RecapView (Summary
                    in RecapSummaryView · Diff in RecapDiffView, parsed by UnifiedDiff ·
                    Comments in RecapCommentsView), RecapStyle (the TUI's words and colours)
  Tools/Standup/    standup (read-only): StandupTool (beagle://standup/<date> → that report; any
                    other standup link → the latest), API/ (GET /v1/standup, /v1/standup/{date|latest}),
                    StandupReportView (opens on the latest: overview, diagrams, tickets most active
                    first) → StandupTicketView (write-up, diagrams, ticket and PR links);
                    StandupListView (every report), StandupStyle (the TUI's state dots and words)
  Tools/RCA/        rca (read-only): RcaTool (beagle://rca/<id> → that RCA; any other rca link →
                    the list), API/ (GET /v1/rca, /v1/rca/{id}, its sections and diagrams),
                    RcaListView (open, finished; archived toggle; unreadable folders) → RcaView
                    (header, tickets and PRs, sections, diagrams) → RcaSectionView (Markdown),
                    RcaStyle (the TUI's severity badges and status words)
  Demo/DemoServer.swift   Debug only: an in-app fake beagle serve (`-demo-server`)
  Demo/DemoFeatures.swift its /v1/features routes (all on at launch; agent busy until forced)
                          and `404 feature_off` for an off tool's routes
  Demo/DemoPush.swift     its /v1/devices routes, and a fake push permission + APNs token;
                          `-demo-notification <link>` posts a real banner for UI tests to tap
  Demo/DemoRex.swift      its /v1/rex/sessions routes
  Demo/DemoTandem.swift   its /v1/tandem routes (one PR per stage)
  Demo/DemoRca.swift      its /v1/rca routes (every severity and status, archived, broken, a wide diagram)
  Demo/DemoStandup.swift  its /v1/standup routes (three reports; the latest has a ticket in every state)
  Demo/DemoRecap.swift    its /v1/recap routes (each state, archived, a big diff, every thread kind)
  Demo/DemoSandbox.swift  its /v1/sandbox routes (running, blocked on a login, done)
  Demo/DemoAgent.swift    its /v1/agent routes (`-demo-agentd-stopped` adds the daemon-down banner)
  Demo/DemoServerMode.swift  its /v1/server-mode routes; POST …/extend moves the demo end
  Assets.xcassets/  AppIcon: the desktop app's beagle, full-bleed (source and how to redo it:
                    README.md "App icon")
Shared/             compiled into the app and the extension: ToolIcon (each pushing tool's name,
                    SF Symbol and tint, drawn as a PNG tile) and ToolNotification (a push →
                    a communication notification from its tool, or the push unchanged)
BeagleNotificationService/  the notification service extension (BeagleNotificationService.appex,
                    embedded in Beagle.app/PlugIns): runs ToolNotification on every
                    `mutable-content` push; Info.plist is BeagleNotificationService-Info.plist
BeagleTests/        unit tests (Swift Testing), hosted by the app; BeagleTestSupport's
                    StubServer; KeychainTests (the real Keychain needs a host app)
  Fixtures/*.json   real `beagle serve` answers for a neutral example store
BeagleUITests/      XCUITest: launch/pairing smoke tests, home + scout screens against
                    the demo server (screenshots kept in the .xcresult), and an
                    opt-in end-to-end test against a real local beagle serve
```

## Adding a tool's screens

1. A folder `Beagle/Tools/<Tool>/` with its models, endpoints
   (`extension BeagleAPI`) and screens.
2. An entry point like `ScoutTool`: a `Tool` whose `screen` returns the
   tool's first view. That view declares the tool's own
   `.navigationDestination`s, so `RootView` stays tool-agnostic.
3. Add it to `Tools.all` in `Tools/Tools.swift`, with its `routes` for
   `beagle://<tool>/…` links.

Anything every tool's screens need (the client, pairing, Keychain, pair
screen, server settings, load state, spinner, Markdown) lives in BeagleKit
(`utils/swift`, see `utils/README.md`), not here.

## Feature switches

Which tools are on is the Mac's (`GET /v1/features`, docs/serve-api.md "Features").
BeagleUI's `FeatureStore` (made by AppDelegate, in the environment) refreshes at launch, on
foreground, on pull-to-refresh on home and after every switch, and caches the last list per
paired Mac. Home lists only tools that are on; a link for an off tool opens home with a banner;
`RemoteContent` shows `FeatureOffView` (the Mac's message, Turn on) for any `404 feature_off`,
using the `featureID` RootView sets on each tool's screens. An older Mac (`404 not_found`) has
every tool on.

Settings always replaces the whole navigation stack (it is never under a
tool's screens), so a new pairing only has to drop screens deeper than a
tool's first one.

The app target is main-actor by default: anything a unit test calls
synchronously (models, parsers, pure helpers such as `TaskView.sections`)
must be `nonisolated`, or the hosted test crashes on an isolation check.

## Pairing and secrets

- The token lives only in the Keychain (service `dev.beagletools.beagle`,
  this device only, after first unlock); the server URL in UserDefaults.
- `Pairing.pair` saves nothing until `/v1/health` answers and `/v1/version`
  accepts the token with `api == 1` and `scout` in `tools`.
- A `beagle://` link that opens the app only pre-fills the pair screen; the
  user still taps Pair.
- `PairingLink` accepts `https://` servers, and `http://` only on loopback
  (local testing against `beagle serve --no-tls`).
- Never commit a real tailnet name, IP, token, team ID or bundle-ID
  override; examples use `mac.example-tailnet.ts.net` and `ABC123DEFG`.

## Refreshing fixtures and the end-to-end test

Fixtures are captured from a real server, never hand-written: build a
throwaway scout store with neutral data (`beagle scout init`, `new`,
`task add` …), point a throwaway `XDG_CONFIG_HOME/beagle/serve.toml` at it
with a fake token, run `beagle serve --no-tls --addr 127.0.0.1 --port <port>`
(any free port), and `curl` each endpoint into `BeagleTests/Fixtures/`. With that server up,
the UI test `testPairsWithALocalServer` pairs the app with it:

```sh
TEST_RUNNER_SCOUT_E2E_SERVER=http://127.0.0.1:<port> \
TEST_RUNNER_SCOUT_E2E_TOKEN=<the fake token> make check-ios
```

Add `TEST_RUNNER_SCOUT_E2E_PROJECT=<id>`, `TEST_RUNNER_SCOUT_E2E_TASK=<task id>`
and `TEST_RUNNER_SCOUT_E2E_TASK_PROGRESS="1 of 5 done"` to also open that
project and check the task row against `beagle scout show`.

It skips itself without those variables (as in CI).

## Rules

- **Gate:** `make check-ios` (= `scripts/ci/ios.sh ios`, the CI job
  `ios`): `swift-format lint --strict` with
  `standards/swift/swift-format.json` (no force unwraps or `try!` outside
  tests, every public declaration documented), unit and UI tests on an iPhone
  simulator, `xcodebuild analyze`, then an unsigned Release build. The project
  builds on `standards/swift/Shared.xcconfig` (Swift 6, complete concurrency,
  warnings are errors) and may not override it. See
  `docs/CODING_STANDARDS.md`, section Swift.
- **400 lines per file** applies to `.swift` too (`scripts/check-file-length.sh`).
- **Signing stays automatic with no team ID.** Never commit
  `DEVELOPMENT_TEAM`, a provisioning profile or manual signing;
  `make standards` fails it (`scripts/ci/ios-standards.mjs`).
- **No personal data:** no real hostnames, tailnet names or tokens in code,
  tests or fixtures. Use `mac.example.ts.net` and obviously fake tokens.
- Test fixtures copy the JSON shapes in `docs/serve-api.md` with neutral
  example data.
