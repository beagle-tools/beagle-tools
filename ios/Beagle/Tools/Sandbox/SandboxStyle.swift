import BeagleUI
import SwiftUI

// A run's status as the `beagle sandbox` TUI draws it (sandbox/tui/src/tui/view.rs): its words,
// symbol and colour, the stop reason in plain words, and the list row's numbers.

extension SandboxStatus {
  /// What the badge and VoiceOver say.
  var label: String { self == .unknown ? "other" : rawValue }

  var symbol: String {
    switch self {
    case .starting: "clock"
    case .running: "play.circle.fill"
    case .stopping: "stop.circle"
    case .blocked: "exclamationmark.octagon.fill"
    case .done: "checkmark.circle.fill"
    case .stopped: "gauge.with.dots.needle.100percent"
    case .killed: "stop.circle.fill"
    case .failed: "xmark.circle.fill"
    case .orphaned: "questionmark.circle.fill"
    case .unknown: "questionmark.circle"
    }
  }

  var color: Color {
    switch self {
    case .starting, .stopping: .yellow
    case .running: .working
    case .blocked: .red
    case .done: .green
    case .stopped: .purple
    case .failed: .red
    case .orphaned: .orange
    case .killed, .unknown: .secondary
    }
  }

  /// Whether the runner is (or should be) working on it.
  var isLive: Bool { [.starting, .running, .stopping].contains(self) }
}

nonisolated enum SandboxFormat {
  /// The design's stop reasons in plain words; anything else as it came.
  static func reason(_ reason: String) -> String {
    switch reason {
    case "done": "done"
    case "blocked_auth": "needs a login"
    case "agent_blocked": "the agent is blocked"
    case "critical_command": "stopped on a risky command"
    case "budget": "hit its budget"
    case "timeout": "hit its time limit"
    case "no_progress": "made no progress"
    case "killed": "stopped by you"
    default: reason.replacingOccurrences(of: "_", with: " ")
    }
  }

  /// "3/10".
  static func rounds(_ run: SandboxRun) -> String { "\(run.round)/\(run.maxRounds)" }

  /// "$1.25 / $5.00".
  static func spend(_ run: SandboxRun) -> String {
    "\(AgentFormat.cost(run.costUsd)) / \(AgentFormat.cost(run.maxUsd))"
  }

  /// "2.0 KiB", like `beagle sandbox net`.
  static func bytes(_ n: Int) -> String {
    switch n {
    case ..<1024: "\(n) B"
    case ..<(1024 * 1024): String(format: "%.1f KiB", Double(n) / 1024)
    default: String(format: "%.1f MiB", Double(n) / 1024 / 1024)
    }
  }

  /// `host`, plus `:port` unless it is 443 (or unknown).
  static func target(_ row: SandboxTraffic) -> String {
    row.port == "443" || row.port == "-" ? row.host : "\(row.host):\(row.port)"
  }
}

/// A capsule with the status's name, for headers.
struct SandboxStatusBadge: View {
  let status: SandboxStatus

  var body: some View {
    Label(status.label.capitalized, systemImage: status.symbol)
      .font(.subheadline.bold())
      .foregroundStyle(status.color)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(status.color.opacity(0.15), in: Capsule())
  }
}

/// The status's symbol; the spinner while it runs.
struct SandboxGlyph: View {
  let status: SandboxStatus

  var body: some View {
    Group {
      if status == .running {
        Spinner().accessibilityLabel("running")
      } else {
        Image(systemName: status.symbol).foregroundStyle(status.color)
          .accessibilityLabel(status.label)
      }
    }
    .font(.body.monospaced())
    .frame(minWidth: 20)
  }
}
