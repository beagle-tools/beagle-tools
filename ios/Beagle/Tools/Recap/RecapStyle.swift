import SwiftUI

// How recap's PR states look on the phone, in one place: the words and colours of the
// `beagle recap` TUI (recap/tui/src/ui/doc.rs).

extension RecapState {
  /// The list's section title (the TUI's group heading).
  nonisolated var title: String {
    switch self {
    case .draft: "Drafts"
    case .open: "Open"
    case .merged: "Merged"
    case .closed: "Closed"
    case .unknown: "Other"
    }
  }

  /// The TUI's upper-case word for a recap's header.
  nonisolated var label: String {
    switch self {
    case .draft: "DRAFT"
    case .open: "OPEN"
    case .merged: "MERGED"
    case .closed: "CLOSED"
    case .unknown: "OTHER"
    }
  }

  var systemImage: String {
    switch self {
    case .draft: "circle.dashed"
    case .open: "circle.fill"
    case .merged: "arrow.triangle.merge"
    case .closed: "xmark.circle"
    case .unknown: "questionmark.circle"
    }
  }

  var color: Color {
    switch self {
    case .open: .green
    case .merged: .purple
    case .closed: .red
    case .draft, .unknown: .secondary
    }
  }
}

/// A state as the TUI's coloured dot and word.
struct RecapStateBadge: View {
  let state: RecapState

  var body: some View {
    Label(state.label, systemImage: state.systemImage)
      .font(.caption.bold())
      .foregroundStyle(state.color)
      .accessibilityLabel(state.title)
  }
}
