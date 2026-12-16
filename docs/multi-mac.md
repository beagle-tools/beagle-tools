# One iPhone, many Macs (design)

The Beagle iPhone app pairs with one Mac today. This design lets it pair with
any number of Macs, pick the one it shows from a menu at the top, and label
every push with the Mac that sent it. Status: proposed.

## Today

- `BeaglePairing.Pairing` holds one `current` link: its server in UserDefaults
  (`pairing.server`) and its token in the Keychain (`beagle-serve-token`).
  `pair()` probes `/v1/health` and `/v1/version` before saving; `unpair()`
  forgets it.
- Almost every screen reads `pairing.current` or `pairing.api`: the tool
  screens (`RootView.toolScreen`), home, `ServerSection`, `ServerModeSection`,
  `FeatureStore` and `Push`.
- `Push` registers this install (`InstallID`, one UUID per install) with the
  one Mac (`PUT /v1/devices/{id}`) and edits its notification settings there.
- `FeatureStore` caches each Mac's feature list in UserDefaults, keyed by the
  server URL.
- The notification service extension (`ios/BeagleNotificationService`) turns
  each push into a message from its tool. It shares no App Group with the
  app, so it cannot read anything the app saved.
- `beagle serve`'s `/v1/version` says `beagle`, `api`, `tools`; a push payload
  carries `beagle: {tool, kind, link}`. `Registration` is
  `deny_unknown_fields`: an older Mac answers `400` to any new field.

## Decisions

### 1. A list of Macs, one selected

`Pairing` keeps a list of Macs and the id of the selected one:

```swift
public struct Mac: Codable, Identifiable, Equatable {
  public let id: String          // phone-made UUID, stable across address/token changes
  public var name: String?       // your name for it; nil = use the default label
  public var server: URL
  public var machine: Machine?   // from /v1/version; nil for an older Mac until it upgrades
}
public struct Machine: Codable, Equatable { public let id: String; public let host: String }
```

- **Stored:** the list (without tokens) as JSON in UserDefaults `pairing.macs`,
  the selection in `pairing.selected`, each token in the Keychain under
  `beagle-serve-token.<mac id>`.
- **`current` stays** and means the selected Mac's link, and `api` its client.
  Every screen that reads them follows the selected Mac with no change.
- **`pair(link)`** probes as today. If `/v1/version`'s `machine.id` matches a
  Mac already in the list, it updates that Mac's server and token (a new
  address or `pair --rotate`) and keeps its name; otherwise it adds a Mac.
  Either way the paired Mac becomes the selected one.
- **`select(id)`, `rename(id, name)`, `remove(id)`** (remove deletes the
  token; the caller unregisters push first, see 5).
- **Label:** `name` if set, else `machine.host`, else the server's host
  (`studio.example-tailnet.ts.net` shows as `studio`, an IP as itself).
- **Migration** runs once in `init`: if `pairing.server` and the old token
  exist and `pairing.macs` does not, it writes a Mac with a new id, copies the
  token to the new account, then deletes the old key and account. A failed
  Keychain write leaves the old pairing in place to retry next launch, so
  nothing is lost. `machine` is filled in by the next `/v1/version` the app
  makes (a launch-time refresh of every Mac's version).

### 2. Machine identity from `beagle serve`

- `beagle serve` makes a random UUID once and keeps it in its state directory
  (`machine-id`, mode 0600). Not the hardware UUID: nothing that identifies
  the Mac outside beagle.
- `host` is the Mac's computer name (`scutil --get ComputerName`, e.g.
  "Studio"), falling back to the host name.
- `/v1/version` adds `"machine": {"id": "…", "host": "…"}`. Additive, so
  `api` stays `1` and older apps ignore it.
- Every push payload adds `"beagle": {…, "machine": {"id": "…", "label": "…"}}`
  where `label` is the name this phone gave the Mac (see 4), else `host`.

### 3. Per-Mac state follows the selected Mac

| Piece | Change |
|---|---|
| API client, tool screens | Through `pairing.api`; screens re-key on the selected Mac's id (`.id(pairing.selected)`) instead of the server URL |
| `FeatureStore` | Cache keyed by Mac id; the old URL-keyed cache is dropped (it is only a cache; the next refresh fills it) |
| `Push` | One registration state per Mac (`states[macID]`); the Notifications screen shows and edits the selected Mac's settings |
| `ServerModeStatus` / `ServerModeSection` | Re-load on the selected Mac's id |
| `RootView` | Switching Macs drops screens deeper than a tool's first one, as a new pairing does today |
| Demo mode (`-demo-server`) | Two demo Macs, so UI tests and previews cover the menu |

Nothing else in the app caches per Mac today.

### 4. Pushes: register with every Mac, label each, open the right Mac

- **Register with every paired Mac**, on launch, on a new APNs token, on
  pairing and on a rename. One install id and one APNs token for all; each
  Mac keeps its own `devices.json` and pushes with its own APNs key.
- **The label comes from the Mac.** The extension cannot read the app's
  names without an App Group, so the phone tells each Mac what to call
  itself: `Registration` gains an optional `mac_label` (your name for that
  Mac; omitted when unnamed). The phone sends it only to a Mac whose
  `/v1/version` has `machine`, so an older Mac never sees the field.
  The Mac keeps it on the device and puts it in each payload's
  `beagle.machine.label` (falling back to its `host`).
- **The extension shows it** in the banner's bold line: `Studio ·
  rate-limit-the-api`. The conversation id gains the machine id, so the same
  project on two Macs does not merge into one thread.
- **A tap** reads `beagle.machine.id`, selects the Mac with that machine id,
  then opens `beagle.link` as today. A push with no machine (an older Mac) or
  an unknown one opens on the selected Mac.

### 5. Removing a Mac

Settings → Macs → a Mac → Remove: `DELETE /v1/devices/{id}` on that Mac (best
effort, as `Push.forget` does today), delete its token and entry, then select
the first remaining Mac (or none, which shows today's "Pair with beagle
serve" state).

### 6. The UI

- **Machine menu:** home's navigation title becomes a menu showing the
  selected Mac's label with a chevron. It lists every Mac (a check on the
  selected one), then "Add a Mac…" (the pair sheet) and "Manage Macs…"
  (Settings → Macs). With one Mac it is still a menu, so naming and adding
  are easy to find. Tool screens do not show it; going home switches.
- **Settings → Macs** replaces today's server section: a row per Mac (label,
  address, reachable or not), "Add a Mac", and a detail screen per Mac with
  Name, address, version and Remove.

## Compatibility

- An app with this change and an older `beagle serve`: pairing, tools and
  pushes all work; the Mac's label falls back to its address; pushes from it
  carry no label and open on the selected Mac.
- An older app and a newer `beagle serve`: unchanged (new fields are ignored).
- Upgrading the app keeps today's pairing (migration, 1).

## Work order

| Task | What |
|---|---|
| 02-pairing-list | BeagleKit `Pairing`: the list, selection, migration, `Mac.label`, tests |
| 03-per-mac-state | `FeatureStore`, `Push` per Mac, server mode, `RootView`, demo Macs |
| 04-machine-menu | The menu on home; Settings → Macs (add, rename, remove) |
| 05-serve-machine-id | serve: `machine-id`, `/v1/version.machine`, `mac_label`, payload `beagle.machine` |
| 06-push-per-mac | App: send `mac_label`; extension label and thread; tap selects the Mac |
| 07-docs | ios README, POWER_USER, serve-api, serve-push |
| 08-release-and-verify | Release serve; verify on the phone with two Macs |

## Open questions for sign-off

1. **Label source.** Recommended: the phone sends `mac_label` to each Mac
   (no new entitlement). Alternative: an App Group shared with the extension
   (renames show instantly, no serve field), but every builder must register
   the group under their own Team, as they already change bundle IDs.
2. **Label every push, or only with two or more Macs?** Recommended: every
   push, as the goal says.
3. **Default label:** the Mac's computer name ("Studio"), recommended, or its
   host name (`studio.local`)?
