import SwiftUI

// How an RCA's severity and status look on the phone, in one place: the words, glyphs and colours
// of the `beagle rca` TUI (rca/tui/src/ui/view/style.rs and the status picker's descriptions).

extension RcaSeverity {
  /// The TUI's four-letter badge.
  nonisolated var badge: String {
    switch self {
    case .critical: "CRIT"
    case .high: "HIGH"
    case .medium: "MED"
    case .low: "LOW"
    case .info: "INFO"
    case .unknown: "????"
    }
  }

  /// The word, for VoiceOver and the header.
  nonisolated var word: String {
    self == .unknown ? "unknown severity" : rawValue
  }

  /// The badge's background (red, light red, yellow, green, grey), under black text.
  var color: Color {
    switch self {
    case .critical: .red
    case .high: Color(red: 1, green: 0.45, blue: 0.45)
    case .medium: .yellow
    case .low: .green
    case .info, .unknown: Color(white: 0.7)
    }
  }
}

/// A severity as the TUI's coloured badge: `CRIT` black on red.
struct RcaSeverityBadge: View {
  let severity: RcaSeverity

  var body: some View {
    Text(severity.badge)
      .font(.caption2.monospaced().bold())
      .foregroundStyle(.black)
      .padding(.horizontal, 5)
      .padding(.vertical, 1)
      .background(severity.color, in: RoundedRectangle(cornerRadius: 3))
      .accessibilityLabel("Severity \(severity.word)")
  }
}

extension RcaStatus {
  /// The status as a word (`final review`).
  nonisolated var word: String {
    switch self {
    case .finalReview: "final review"
    case .unknown: "unknown"
    default: rawValue
    }
  }

  /// What it means, as the TUI's status picker says it.
  nonisolated var meaning: String {
    switch self {
    case .investigating: "actively debugging"
    case .fixing: "root cause found; writing the fix"
    case .review: "write-up done; fix PR out for review"
    case .agent: "handed off to an automated agent"
    case .finalReview: "fix merged; working the final checklist"
    case .finished: "verified and closed"
    case .unknown: "a status this app doesn't know"
    }
  }

  /// The TUI's glyph as an SF Symbol: a spinner for the two live statuses, then ◐ ⚙ ◒ ✔.
  var systemImage: String {
    switch self {
    case .investigating: "magnifyingglass"
    case .fixing: "hammer"
    case .review: "circle.lefthalf.filled"
    case .agent: "gearshape"
    case .finalReview: "circle.bottomhalf.filled"
    case .finished: "checkmark.circle"
    case .unknown: "questionmark.circle"
    }
  }

  /// The TUI's colours (light red, orange, yellow, magenta, light blue, green), darkened where
  /// they would vanish on white.
  var color: Color {
    switch self {
    case .investigating: Color(red: 1, green: 0.45, blue: 0.45)
    case .fixing: .orange
    case .review: Color(red: 0.85, green: 0.65, blue: 0)
    case .agent: Color(red: 0.85, green: 0.3, blue: 0.85)
    case .finalReview: .cyan
    case .finished: .green
    case .unknown: .secondary
    }
  }
}

/// A status as the TUI's coloured glyph and its word.
struct RcaStatusBadge: View {
  let status: RcaStatus

  var body: some View {
    Label(status.word, systemImage: status.systemImage)
      .font(.caption.bold())
      .foregroundStyle(status.color)
      .accessibilityLabel("Status \(status.word)")
  }
}
