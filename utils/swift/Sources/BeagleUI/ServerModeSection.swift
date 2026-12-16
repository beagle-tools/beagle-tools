import BeagleAPI
import BeaglePairing
import SwiftUI

/// A home-screen card: whether the paired Mac is in `beagle server-mode`, and for how long
/// (`Server mode: on · 2h left` or `Server mode: off`), with the Mac's last checklist.
///
/// Reads the `Pairing` from the environment and shows nothing until paired. Refreshes every
/// 30 seconds while the app is in the foreground. `beagle serve` runs only while server mode is
/// on, so a Mac that refuses the connection or doesn't answer reads as off.
///
/// A timed session's summary is a button: it opens the extend sheet (+1h … +8h,
/// `POST /v1/server-mode/extend`), and the card shows the Mac's answer as soon as it comes.
public struct ServerModeSection: View {
  @Environment(Pairing.self) private var pairing
  @Environment(\.scenePhase) private var phase
  let status: ServerModeStatus

  /// The card, drawn from `status`; the screen holding it presents the extend sheet with
  /// `serverModeExtendSheet(_:)`.
  public init(status: ServerModeStatus) {
    self.status = status
  }

  /// The view's content.
  public var body: some View {
    if pairing.current != nil {
      Section("Mac") {
        row
      }
      .task(id: TaskKey(link: pairing.current, active: phase == .active)) {
        // Another Mac's server mode never shows under this one.
        if status.mac != pairing.selectedID { status.reset(for: pairing.selectedID) }
        guard phase == .active else { return }
        while !Task.isCancelled {
          if let api = pairing.api { await status.load(api) }
          try? await Task.sleep(for: .seconds(30))
        }
      }
    }
  }

  @ViewBuilder private var row: some View {
    let remote = status.remote
    let unreachable = status.unreachable
    if let mode = remote.value {
      VStack(alignment: .leading, spacing: 4) {
        if mode.canExtend && !unreachable {
          Button {
            status.extendShown = true
          } label: {
            HStack {
              summary(mode, id: nil)
              Spacer()
              Label("Extend", systemImage: "plus.circle.fill")
                .font(.subheadline.bold())
                .foregroundStyle(Color.accentColor)
            }
          }
          .buttonStyle(.borderless)
          .accessibilityElement(children: .ignore)
          .accessibilityLabel("Extend server mode")
          .accessibilityValue(mode.summary)
          .accessibilityAddTraits(.isButton)
          .accessibilityIdentifier("home.serverMode.extend")
        } else {
          summary(mode, id: "home.serverMode")
        }
        if let details = unreachable ? Self.notAnswering : Self.details(mode) {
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

  /// `Server mode: on · 2h left`, green while on.
  private func summary(_ mode: ServerMode, id: String?) -> some View {
    HStack {
      Image(systemName: mode.on ? "bolt.horizontal.circle.fill" : "moon.zzz")
        .accessibilityHidden(true)
      Text(mode.summary)
        .accessibilityIdentifier(id ?? "")
    }
    .foregroundStyle(mode.on ? Color.green : Color.secondary)
    .font(.headline)
  }

  /// The line under an off summary when the Mac didn't answer.
  static let notAnswering = "Your Mac isn't answering: beagle serve runs only in server mode."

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

  /// Whether `error` means beagle serve is down, so server mode is off.
  ///
  /// Nothing listening, or the Mac asleep. The phone being offline, a bad certificate or a
  /// server error are still errors.
  nonisolated static func meansOff(_ error: Error) -> Bool {
    guard case APIError.transport(let e) = error else { return false }
    return [.cannotConnectToHost, .timedOut].contains(e.code)
  }
}

/// What restarts the refresh loop: a new pairing, or the app coming to the foreground.
private struct TaskKey: Equatable {
  let link: PairingLink?
  let active: Bool
}
