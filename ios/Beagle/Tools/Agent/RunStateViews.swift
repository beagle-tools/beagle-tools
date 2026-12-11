import BeagleUI
import SwiftUI

// Run-state symbols and colours (agenttop's: agent/lib/top/src/widgets.rs
// `state_style`, with succeeded green as on every other beagle screen), and
// the refresh that speeds up while something is live.

extension RunState {
  /// What VoiceOver and the detail header say.
  var label: String {
    switch self {
    case .timedout: "timed out"
    default: rawValue
    }
  }

  var symbol: String {
    switch self {
    case .pending: "clock"
    case .running: "play.circle.fill"
    case .succeeded: "checkmark.circle.fill"
    case .failed: "xmark.circle.fill"
    case .timedout: "hourglass.circle.fill"
    case .killed: "stop.circle.fill"
    case .unknown: "questionmark.circle"
    }
  }

  var color: Color {
    switch self {
    case .pending: .yellow
    case .running: .working
    case .succeeded: .green
    case .failed: .red
    case .timedout: .purple
    case .killed, .unknown: .secondary
    }
  }
}

/// A run's state symbol; the spinner while it runs, a dotted circle when there is no run yet.
struct RunGlyph: View {
  let state: RunState?
  var spinning = false

  var body: some View {
    Group {
      if spinning || state == .running {
        Spinner().accessibilityLabel("running")
      } else if let state {
        Image(systemName: state.symbol).foregroundStyle(state.color)
          .accessibilityLabel(state.label)
      } else {
        Image(systemName: "circle.dotted").foregroundStyle(.secondary)
          .accessibilityLabel("never run")
      }
    }
    .font(.body.monospaced())
    .frame(minWidth: 20)
  }
}

/// A capsule with the state's name, for headers.
struct RunStateBadge: View {
  let state: RunState

  var body: some View {
    Label(state.label.capitalized, systemImage: state.symbol)
      .font(.subheadline.bold())
      .foregroundStyle(state.color)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(state.color.opacity(0.15), in: Capsule())
  }
}

/// How long a screen waits between refreshes.
///
/// `watching`: the user asked to follow it live (the "Running only" toggle, a running
/// run's log), so a run that starts shows within seconds. `live`: something on screen is
/// running. Otherwise rarely. Each wait starts after the last answer arrives, so a screen
/// never has two requests in flight.
nonisolated enum RefreshPace {
  static func interval(live: Bool, watching: Bool) -> Duration {
    if watching { return .seconds(2) }
    return live ? .seconds(3) : .seconds(15)
  }
}

/// Pull to refresh, plus a refresh on `RefreshPace` while the screen is shown and the app
/// is in the foreground.
struct LiveRefresh: ViewModifier {
  let live: Bool
  let watching: Bool
  let action: () async -> Void
  @Environment(\.scenePhase) private var phase

  func body(content: Content) -> some View {
    content
      .refreshable { await action() }
      .task(id: Key(active: phase == .active, live: live, watching: watching)) {
        guard phase == .active else { return }
        while !Task.isCancelled {
          await action()
          try? await Task.sleep(for: RefreshPace.interval(live: live, watching: watching))
        }
      }
  }

  private struct Key: Equatable {
    let active: Bool
    let live: Bool
    let watching: Bool
  }
}

extension View {
  /// Pull to refresh, and `action` every few seconds while `live` or `watching`, less often
  /// otherwise (`RefreshPace`).
  func liveRefresh(
    _ live: Bool, watching: Bool = false, _ action: @escaping () async -> Void
  ) -> some View {
    modifier(LiveRefresh(live: live, watching: watching, action: action))
  }
}
