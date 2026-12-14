import BeagleAPI
import SwiftUI

/// What a tool's screen shows when its tool is turned off on the Mac: the Mac's own words, and a
/// Turn on button when the screen knows its tool (the `featureID` environment value) and the
/// app has a ``FeatureStore``.
///
/// Showing it refreshes the store, so home drops the tool too.
public struct FeatureOffView: View {
  let message: String
  let turnedOn: (() async -> Void)?
  @Environment(FeatureStore.self) private var store: FeatureStore?
  @Environment(\.featureID) private var id
  @State private var turning = false
  @State private var problem: String?

  /// Shows `message`; after a successful Turn on, runs `turnedOn` (to reload the screen).
  public init(message: String, turnedOn: (() async -> Void)? = nil) {
    self.message = message
    self.turnedOn = turnedOn
  }

  /// The view's content.
  public var body: some View {
    ContentUnavailableView {
      Label("Turned off on your Mac", systemImage: "power.circle")
    } description: {
      VStack(spacing: 8) {
        Text(message).accessibilityIdentifier("featureOff.message")
        if let problem {
          Text(problem).foregroundStyle(.red).accessibilityIdentifier("featureOff.problem")
        }
      }
    } actions: {
      if let store, let id {
        Button {
          Task { await turnOn(store, id) }
        } label: {
          if turning { ProgressView() } else { Text("Turn on") }
        }
        .buttonStyle(.borderedProminent)
        .disabled(turning)
        .accessibilityIdentifier("featureOff.turnOn")
      }
    }
    .task { await store?.refresh() }
  }

  private func turnOn(_ store: FeatureStore, _ id: String) async {
    turning = true
    defer { turning = false }
    do {
      try await store.turn(id, on: true)
      problem = nil
      await turnedOn?()
    } catch {
      problem = Self.refusal(error)
    }
  }

  /// The Mac's words for a refused switch (`409`), else the usual description.
  nonisolated public static func refusal(_ error: Error) -> String {
    if case APIError.server(409, _, let message) = error, !message.isEmpty { return message }
    return error.localizedDescription
  }
}

private struct FeatureIDKey: EnvironmentKey {
  static let defaultValue: String? = nil
}

extension EnvironmentValues {
  /// The beagle tool whose screens these are, such as `rca`.
  ///
  /// ``FeatureOffView`` turns it on.
  public var featureID: String? {
    get { self[FeatureIDKey.self] }
    set { self[FeatureIDKey.self] = newValue }
  }
}
