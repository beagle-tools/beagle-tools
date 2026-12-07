import BeagleAPI
import BeaglePairing
import SwiftUI

/// A home-screen card: whether the paired Mac is in `beagle server-mode`, and for how long
/// (`Server mode: on · 2h left` or `Server mode: off`), with the Mac's last checklist.
///
/// Reads the `Pairing` from the environment and shows nothing until paired. Refreshes every
/// 30 seconds while the app is in the foreground.
public struct ServerModeSection: View {
  @Environment(Pairing.self) private var pairing
  @Environment(\.scenePhase) private var phase
  @State private var remote = Remote<ServerMode>()

  /// The section.
  public init() {}

  /// The view's content.
  public var body: some View {
    if pairing.current != nil {
      Section("Mac") {
        row
      }
      .task(id: TaskKey(server: pairing.current?.server, active: phase == .active)) {
        guard phase == .active else { return }
        while !Task.isCancelled {
          await load()
          try? await Task.sleep(for: .seconds(30))
        }
      }
    }
  }

  @ViewBuilder private var row: some View {
    if let mode = remote.value {
      VStack(alignment: .leading, spacing: 4) {
        HStack {
          Image(systemName: mode.on ? "bolt.horizontal.circle.fill" : "moon.zzz")
            .accessibilityHidden(true)
          Text(mode.summary)
            .accessibilityIdentifier("home.serverMode")
        }
        .foregroundStyle(mode.on ? Color.green : Color.secondary)
        .font(.headline)
        if let details = Self.details(mode) {
          Text(details).font(.footnote).foregroundStyle(.secondary)
            .accessibilityIdentifier("home.serverMode.details")
        }
        if let error = remote.error {
          Text(error).font(.footnote).foregroundStyle(.red)
        }
      }
      .padding(.vertical, 2)
    } else if let error = remote.error {
      Label("Server mode: unknown — \(error)", systemImage: "exclamationmark.triangle")
        .font(.footnote)
        .foregroundStyle(.red)
        .accessibilityIdentifier("home.serverMode")
    } else {
      HStack {
        Text("Server mode")
        Spacer()
        ProgressView()
      }
    }
  }

  /// The line under the summary: lid, startup file, checklist; nil when off or nothing to say.
  nonisolated static func details(_ mode: ServerMode) -> String? {
    guard mode.on else { return nil }
    var parts: [String] = []
    if mode.lid { parts.append("lid closed ok") }
    if let startup = mode.startup {
      parts.append("\(startup.file) \(startup.running ? "running" : "exited")")
    }
    if let checks = mode.checks {
      var counts = ["\(checks.ok) ok"]
      if !checks.warnings.isEmpty { counts.append("\(checks.warnings.count) ⚠") }
      if !checks.failures.isEmpty { counts.append("\(checks.failures.count) ✗") }
      parts.append("checks: " + counts.joined(separator: ", "))
    }
    return parts.isEmpty ? nil : parts.joined(separator: " · ")
  }

  private func load() async {
    guard let api = pairing.api else { return }
    remote.apply(await Remote.fetch { try await api.serverMode() })
  }
}

/// What restarts the refresh loop: a new pairing, or the app coming to the foreground.
private struct TaskKey: Equatable {
  let server: URL?
  let active: Bool
}
