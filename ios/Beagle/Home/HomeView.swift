import BeaglePairing
import BeagleUI
import SwiftUI

/// Where the home screen navigates: a tool's screens, or Settings (and its Notifications,
/// Features and per-Mac screens).
enum HomeRoute: Hashable {
  case tool(String)
  case settings
  case notifications
  case features
  case mac(String)
}

/// The home screen: the Mac's server mode, the tools that are on, and Settings.
///
/// Server mode is BeagleUI's ServerModeSection (once paired); the tools are those the Mac's
/// feature switches leave on (the features store), each opening its own screens. Pull to refresh
/// asks the Mac again which tools are on.
struct HomeView: View {
  @Environment(Pairing.self) private var pairing
  @Environment(FeatureStore.self) private var features
  @Binding var path: NavigationPath
  /// The Mac's server mode; a `beagle://server-mode/extend` link sets its `extendShown`.
  let serverMode: ServerModeStatus
  /// A tool whose link opened while it is off: a banner says so, until it is on again.
  @Binding var offNotice: String?

  /// Whether `url` is the link server mode's "ends in 15 min" push carries
  /// (`beagle://server-mode/extend`, docs/serve-push.md), which opens the extend sheet here.
  nonisolated static func opensExtendSheet(_ url: URL) -> Bool {
    url.scheme?.lowercased() == "beagle" && url.host()?.lowercased() == "server-mode"
      && url.pathComponents.filter { $0 != "/" } == ["extend"]
  }

  var body: some View {
    List {
      if pairing.current == nil {
        Section {
          Button {
            path = NavigationPath([HomeRoute.settings])
          } label: {
            Label(
              "Pair with `beagle serve` on your Mac to see your tools.",
              systemImage: "exclamationmark.circle")
          }
          .accessibilityIdentifier("home.notPaired")
        }
      }
      if let id = offNotice, !features.isOn(id), let tool = Tools.named(id) {
        Section {
          Label("\(tool.name) is off on your Mac", systemImage: "power.circle")
            .accessibilityIdentifier("home.featureOff")
          Button("Open Settings → Features") {
            offNotice = nil
            path = NavigationPath([HomeRoute.settings, HomeRoute.features])
          }
          .accessibilityIdentifier("home.featureOff.open")
        }
      }
      ServerModeSection(status: serverMode)
      Section("Tools") {
        ForEach(Tools.visible(isOn: features.isOn)) { tool in
          NavigationLink(value: HomeRoute.tool(tool.id)) { ToolRow(tool: tool) }
            .accessibilityIdentifier("tool.\(tool.id)")
        }
      }
    }
    .navigationTitle("Beagle")
    .refreshable { await features.refresh() }
    .serverModeExtendSheet(serverMode)
    .toolbar {
      if pairing.current != nil {
        ToolbarItem(placement: .topBarLeading) { MachineMenu(path: $path) }
      }
      ToolbarItem(placement: .topBarTrailing) {
        NavigationLink(value: HomeRoute.settings) {
          Label("Settings", systemImage: "gear")
        }
        .accessibilityIdentifier("home.settings")
      }
    }
  }
}

/// A tool's row: icon, name and one line on what it is.
struct ToolRow: View {
  let tool: Tool

  var body: some View {
    HStack(spacing: 14) {
      Image(systemName: tool.systemImage)
        .font(.title2)
        .frame(width: 36)
        .foregroundStyle(Color.accentColor)
      VStack(alignment: .leading, spacing: 3) {
        Text(tool.name).font(.headline)
        Text(tool.summary).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
      }
    }
    .padding(.vertical, 4)
    .accessibilityElement(children: .combine)
  }
}
