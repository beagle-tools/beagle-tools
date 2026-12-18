# beagle-utils

Small, dependency-free helpers shared by the apps in this monorepo
(`beagle/`, `scout/`, `recap/`, `standup/`, `tandem/`, `rca/`, `agent/`):
the bones every beagle in the pack would otherwise bury separately. Members
of the repo-root Cargo workspace, MSRV 1.79: `beagle-utils` (this
directory, std-only) and `beagle-tui` (`tui/`, terminal-UI pieces). Plus
BeagleKit (`swift/`), the Swift package for the iPhone app.

These are libraries, not tools: nothing here installs on its own. Use them
from a crate in this workspace (`beagle-utils = { workspace = true }`, with
`features = ["gh"]` and so on as needed).

## Modules

| Module     | What it holds                                                              |
|------------|----------------------------------------------------------------------------|
| `paths`    | `$HOME` / XDG base-dir resolution, `~` expansion (pure `_from` variants)    |
| `process`  | Augmented `PATH` for GUI-launched apps, preset `Command`, `which`, bounded `output_with_timeout` (kill + reap on expiry) |
| `shell`    | POSIX single-quote escaping                                                |
| `text`     | Char-safe truncation (`…`), byte truncation, one-line collapsing           |
| `duration` | Compact human durations (`1h2m`) and single-unit ages (`3m`)               |
| `fs`       | Atomic writes (temp sibling + fsync + rename), optional reads              |
| `notify`   | AppleScript string escaping                                                |
| `firewall` | Whether the macOS application firewall lets the phone reach `beagle serve`'s binary (`--getglobalstate` / `--listapps`; `--getappblocked` lies for unlisted programs): `Problem::Blocks` or `Stale` entries of gone beagle versions; used by `beagle doctor` and `beagle server-mode` |
| `claude_tools` | Claude Code tool rules: `ToolRules` (the `--allowedTools`/`--disallowedTools` flags, as argv or shell words) and `GH_WRITE_DENY`, the GitHub write guard; shared by agentd and `beagle crew` |
| `agent_env` | Keeps GitHub write access away from coding agents a tool runs as child processes (`deny_github`: dummy `GH_TOKEN`, empty `gh` config, no git credentials or SSH) |
| `gh`       | The GitHub CLI: `run`/`output` on the augmented `PATH` under a timeout, actionable errors, `PrState` + `pr_state`, `accounts`/`token_for`; `RepoRef` (`owner/repo`, `owner/repo#n`, github.com and git remote URLs) and `mapping`, the user's repo → account file (`$XDG_CONFIG_HOME/beagle/github.toml`: `default`, `[orgs]`, `[repos]`; `resolve` gives the account and its source), read by the sandbox and agentd — only with the `gh` feature |
| `events`   | The phone-notification event spools (`events/<tool>.jsonl`): the `Record` shape, the one-write `append` with rotation, `BEAGLE_EVENTS`, and `terminal_tail` for pane output — only with the `events` feature |
| `features` | Feature switches: the registry of tools (core, hard needs, soft uses), `features.toml` (`Switches`: forgiving read, atomic write that keeps unknown lines), the on/off rules (`plan`, `Refusal` with serve's codes) and the JSON `Document` — only with the `features` feature |
| `keychain` | The macOS Keychain kept readable across `beagle` upgrades: items written and read through Apple's `/usr/bin/security` (values base64 on stdin, a 10 s deadline), migrating items older builds stored through the Security framework; used by `beagle sandbox auth` and `beagle serve secrets` — only with the `keychain` feature |
| `log`      | `tracing` subscriber init — only with the `tracing` feature                |
| `update`   | Self-update from GitHub releases: a `Channel` (repo, tag prefix, tarball), version parsing, release listing via `curl`, download + sha256 verify + atomic swap — only with the `update` feature |

## `beagle-tui` (`tui/`)

Terminal-UI pieces shared by the beagle TUIs (`beagle rca`, `beagle scout`,
`beagle recap`, `beagle standup`, `beagle tandem`). Depends on `ratatui`,
`crossterm`, `notify`, `serde` and `toml`, which is why it is a separate crate: `beagle-utils` stays std-only.

| Module      | What it holds                                                                  |
|-------------|--------------------------------------------------------------------------------|
| `markdown`  | Minimal, panic-free markdown → styled lines (prose vs preformatted)            |
| `ansi`      | ANSI SGR → styled `Text`, for colourised ASCII diagrams                        |
| `wrap`      | `DocLine` and word-wrapping layout with a source-line map                      |
| `docview`   | `DocView`: scrolling document pane with line cursor, visual select, pan, keys  |
| `doc`       | Document building blocks: dim text, rules, link rows, diagram blocks           |
| `widgets`   | Pane borders, centred overlays, cursor painting                                |
| `chrome`    | The `?` help sheet (`draw_help`, optional fuzzy filter) and the footer (`draw_footer` / `footer_line`, `Tone`) every TUI uses |
| `fuzzy`     | Case-insensitive subsequence matching with highlight positions (filters, finders, help) |
| `watch`     | Recursive filesystem watcher + per-frame drain, for live reload                |
| `clipboard` | Copy via `pbcopy` / `wl-copy` / `xclip` / `xsel`, falling back to OSC 52 (works over SSH) |
| `links`     | `extract_urls` from text; open a URL with `open` / `xdg-open`, detached        |
| `delta`     | Run `delta --side-by-side` on a diff (bounded), for a Diff tab; `None` falls back to plain |
| `config`    | `AppDirs`: store root from `--root` → `$<APP>_ROOT` → config → ancestor → cwd  |
| `version_picker` | The interactive `version list` picker over an `update::Channel`'s releases |
| `pane_resize` | `SideResize`: the shared `w` resize mode for a side pane's width (limits, reset, keys) |
| `keymap`    | `STANDARD`: the standard TUI keymap as data, which every TUI's keymap test walks (mirrored in `standards/tui-standards.json`) |

### The side-pane resize standard

Every beagle TUI with a side pane (a list or sidebar beside a main pane):
rca, scout, recap, standup and Tandem's review TUI, binds **`w`** to resize mode through `beagle_tui::pane_resize`, and
binds `w` to nothing else. Keep a `SideResize` in the app, draw the side
pane at `pane.width(total)`, call `pane.start()` on `w` (or say how to show
the pane when it is hidden), and while `pane.is_active()` hand every key to
`pane.handle_key(key, pane.last_total())`:

- `←`/`h` narrow and `→`/`l` widen the pane by 2 columns; `0` restores the
  app's default; `Esc`, `Enter`, `w` and `q` leave (q never quits here);
  every other key is ignored.
- The side pane stays within 20–100 columns and the main pane keeps 40; on
  a terminal too narrow for both, the side pane keeps its minimum
  (`PaneLimits::STANDARD`).
- The default is the app's own: `DefaultWidth::Fixed` columns or a clamped
  `Fraction` of the screen.
- The width is not saved: a restart returns to the default. Show
  `pane_resize::HINT` in the footer while resizing and list
  `pane_resize::HELP` in the `?` overlay.
- agenttop (`agent/`) has no resizable side pane, so it has no resize
  mode: its `w` reads a step's write-up.

## BeagleKit (`swift/`)

The Swift package the beagle iPhone apps share, the way the Rust tools share
the crates above. iOS 17+, Swift 6, no third-party dependencies. An app's
Xcode project references it as a local package (`../utils/swift` from
`ios/`).

| Library | What it holds |
|---|---|
| `BeagleAPI` | The `beagle serve` client: `BeagleAPI` (bearer token, `get` for each tool's endpoints, health, version), `APIError` (readable messages), `Health`, `ServerVersion`, `ServerMode` (`/v1/server-mode`, `extendServerMode` for `POST /v1/server-mode/extend`), `ErrorBody`, `Timestamp` |
| `BeaglePairing` | `PairingLink` (`beagle://pair?url=…&token=…`), `Mac` and `Pairing` (every paired Mac, one selected; verify, then save; refuses a server without the app's tool; migrates the single pairing of older builds), `SecretStore` with `Keychain` and `MemorySecretStore` |
| `BeaglePush` | `Push` (permission, the APNs token, registering with the Mac, per-tool settings there), `PushAuthorizer` with `SystemPushAuthorizer`, `InstallID` (docs/serve-push.md) |
| `BeagleUI` | `PairView` (scan, paste or type), `QRScanner` (VisionKit), `MacDetailView` (Settings → Macs → one Mac: name, address, status, Pair again, Remove; Remove asks the Mac to forget the phone), `ServerModeSection` (home screen: "Server mode: on · 2h left" from `/v1/server-mode`; a timed session's summary opens the +1h…+8h extend sheet), `NotificationSettingsSection` (one section per tool from the server's catalog), `Remote` + `RemoteContent` + `.autoRefresh`, `Spinner` (the TUIs' braille spinner), `Markdown` + `MarkdownView` |
| `BeagleTestSupport` | Tests only: `StubServer`, a fake `beagle serve` behind URLProtocol |

Tool-specific models, endpoints (an `extension BeagleAPI` in the app) and
screens stay in the app. Gate: `scripts/ci/ios.sh utils/swift` (in
`make check-ios` and CI's `ios` job): swift-format, the package tests with a
coverage floor (`standards/swift/coverage.json`), DocC with warnings as errors,
the static analyzer, and an unsigned Release build. Package tests have no
Keychain access in the simulator, so `Keychain` itself is tested by the app
(`ios/BeagleTests/KeychainTests.swift`).

## Rules

- Only code used by **two or more** apps goes here.
- Std-only by default; anything heavier sits behind an opt-in feature.
- App-specific error types stay in the apps — functions here return
  `std::io::Result`, `Option`, or plain values.
