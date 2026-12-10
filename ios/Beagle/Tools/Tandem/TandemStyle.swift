import SwiftUI

// How tandem's stages and verdicts look on the phone, in one place: the words and colours of the
// `beagle tandem` TUI (tandem/lib/queue/src/ui/view.rs, verdict.rs).

extension TandemStage {
  /// The queue section this stage is listed under; merged and closed PRs share one.
  nonisolated var section: TandemStage { self == .closed ? .merged : self }

  /// The section title.
  nonisolated var title: String {
    switch self {
    case .ready: "Ready"
    case .reviewing: "Reviewing"
    case .queued: "Queued"
    case .failed: "Failed"
    case .done: "Done"
    case .merged, .closed: "Merged / closed"
    case .unknown: "Other"
    }
  }

  /// The TUI's stage glyph, as an SF Symbol.
  var systemImage: String {
    switch self {
    case .ready: "circle.fill"
    case .reviewing: "arrow.triangle.2.circlepath"
    case .queued: "circle.dotted"
    case .failed: "xmark.circle.fill"
    case .done: "checkmark"
    case .merged: "arrow.triangle.merge"
    case .closed: "nosign"
    case .unknown: "questionmark.circle"
    }
  }

  var color: Color {
    switch self {
    case .ready: .green
    case .reviewing: .yellow
    case .failed: .red
    case .merged: .purple
    case .queued, .done, .closed, .unknown: .secondary
    }
  }
}

extension TandemVerdict {
  /// The TUI's short badge for the PR list.
  nonisolated var badge: String {
    switch self {
    case .mergeable: "merge"
    case .withSuggestions: "merge+"
    case .withUnknowns: "merge?"
    case .notMergeable: "block"
    case .unknown: "verdict?"
    }
  }

  /// The TUI's words for the verdict, for a PR's header.
  nonisolated var label: String {
    switch self {
    case .mergeable: "Mergeable"
    case .withSuggestions: "Mergeable with suggestions"
    case .withUnknowns: "Mergeable but there are some unknowns"
    case .notMergeable: "Not mergeable, there are issues"
    case .unknown: "Unknown verdict"
    }
  }

  var color: Color {
    switch self {
    case .mergeable: .green
    case .withSuggestions: .cyan
    case .withUnknowns: .yellow
    case .notMergeable: .red
    case .unknown: .secondary
    }
  }
}

/// A verdict as a small coloured capsule, like the TUI's badge.
struct TandemVerdictBadge: View {
  let verdict: TandemVerdict

  var body: some View {
    Text(verdict.badge)
      .font(.caption.bold())
      .foregroundStyle(verdict.color)
      .padding(.horizontal, 6)
      .padding(.vertical, 2)
      .background(verdict.color.opacity(0.15), in: Capsule())
      .accessibilityLabel(verdict.label)
  }
}
