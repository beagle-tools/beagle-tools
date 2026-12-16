import BeaglePairing
import BeagleUI
import SwiftUI

/// The menu at the top of home: which Mac the app shows, with Add a Mac and Manage Macs.
///
/// Shown once paired (docs/multi-mac.md).
struct MachineMenu: View {
  @Environment(Pairing.self) private var pairing
  @Binding var path: NavigationPath
  @State private var showPair = false

  var body: some View {
    Menu {
      Picker("Mac", selection: selection) {
        ForEach(pairing.macs) { mac in
          Text(mac.label).tag(mac.id)
        }
      }
      Divider()
      Button("Add a Mac…", systemImage: "plus") { showPair = true }
        .accessibilityIdentifier("machine.add")
      Button("Manage Macs…", systemImage: "gear") { path = NavigationPath([HomeRoute.settings]) }
        .accessibilityIdentifier("machine.manage")
    } label: {
      HStack(spacing: 4) {
        Image(systemName: "desktopcomputer")
        Text(pairing.selected?.label ?? "Mac").lineLimit(1)
        Image(systemName: "chevron.down").font(.caption.bold())
      }
    }
    .accessibilityIdentifier("home.machine")
    .accessibilityLabel("Mac: \(pairing.selected?.label ?? "none")")
    .sheet(isPresented: $showPair) { PairView() }
  }

  /// The selected Mac's id, switching on a pick.
  private var selection: Binding<String> {
    Binding(get: { pairing.selectedID ?? "" }, set: { pairing.select($0) })
  }
}

/// Settings' list of Macs: each opens its own screen (name, address, Remove); Add a Mac pairs
/// another.
struct MacsSection: View {
  @Environment(Pairing.self) private var pairing
  @State private var showPair = false

  var body: some View {
    Section("Macs") {
      if pairing.macs.isEmpty {
        Text("Not paired")
          .foregroundStyle(.secondary)
          .accessibilityIdentifier("settings.notPaired")
      }
      ForEach(pairing.macs) { mac in
        NavigationLink(value: HomeRoute.mac(mac.id)) {
          HStack {
            VStack(alignment: .leading, spacing: 2) {
              Text(mac.label)
              Text(pairing.link(for: mac)?.displayName ?? mac.server.absoluteString)
                .font(.footnote).foregroundStyle(.secondary)
            }
            Spacer()
            if mac.id == pairing.selectedID {
              Image(systemName: "checkmark").foregroundStyle(Color.accentColor)
                .accessibilityLabel("Shown")
            }
          }
        }
        .accessibilityIdentifier("settings.mac.\(mac.label)")
      }
      // The sheet hangs off a row: a .sheet on a Section inside a Form never shows.
      Button(pairing.macs.isEmpty ? "Pair with your Mac" : "Add a Mac") { showPair = true }
        .accessibilityIdentifier("settings.pair")
        .sheet(isPresented: $showPair) { PairView() }
    }
  }
}
