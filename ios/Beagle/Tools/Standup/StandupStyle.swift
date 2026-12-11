import SwiftUI

// How standup's ticket states look on the phone, in one place: the colours of the `beagle standup`
// TUI (standup/tui/src/ui/doc.rs, `state_color`).

extension StandupStateKind {
  /// The bucket in words, for VoiceOver and a ticket with no tracker state.
  nonisolated var word: String {
    switch self {
    case .progress: "in progress"
    case .review: "in review"
    case .blocked: "blocked"
    case .done: "done"
    case .todo: "to do"
    case .other: "other"
    }
  }

  /// The TUI's colour: progress yellow, review magenta, blocked red, done green, todo blue.
  var color: Color {
    switch self {
    case .progress: .yellow
    case .review: .purple
    case .blocked: .red
    case .done: .green
    case .todo: .blue
    case .other: .secondary
    }
  }
}

extension StandupTicket {
  /// What the row and header say: the tracker's state (`In Review`), else the bucket's word.
  nonisolated var stateLabel: String { state ?? stateKind.word }
}

/// The words a report's header shows, kept pure so tests can read them.
nonisolated enum StandupFacts {
  /// `Friday · 2026-11-20`.
  static func day(_ report: StandupReport) -> String { "\(report.weekday) · \(report.date)" }

  /// `since 2026-11-19`, or nil when the report doesn't say.
  static func since(_ since: String?) -> String? { since.map { "since \($0)" } }

  /// `1 ticket`, `3 tickets`.
  static func tickets(_ count: Int) -> String { count == 1 ? "1 ticket" : "\(count) tickets" }

  /// How many tickets sit in each tracker state, in the order they first appear (most active
  /// first), like the TUI's header: (`In Progress`, .progress, 1), (`In Review`, .review, 2).
  static func counts(_ tickets: [StandupTicket]) -> [(
    label: String, kind: StandupStateKind, count: Int
  )] {
    var out: [(label: String, kind: StandupStateKind, count: Int)] = []
    for ticket in tickets {
      if let i = out.firstIndex(where: { $0.label == ticket.stateLabel }) {
        out[i].count += 1
      } else {
        out.append((label: ticket.stateLabel, kind: ticket.stateKind, count: 1))
      }
    }
    return out
  }

  /// `acme/widgets#42` for a GitHub PR URL, else the URL as given.
  static func prLabel(_ url: String) -> String {
    guard let parsed = URL(string: url), parsed.host() == "github.com" else { return url }
    let parts = parsed.pathComponents.filter { $0 != "/" }
    guard parts.count >= 4, parts[2] == "pull" else { return url }
    return "\(parts[0])/\(parts[1])#\(parts[3])"
  }
}

/// A ticket's state as the TUI's coloured dot and word.
struct StandupStateBadge: View {
  let ticket: StandupTicket

  var body: some View {
    HStack(spacing: 4) {
      Circle().fill(ticket.stateKind.color).frame(width: 8, height: 8)
      Text(ticket.stateLabel)
    }
    .font(.caption.bold())
    .foregroundStyle(ticket.stateKind.color)
    .accessibilityElement(children: .combine)
    .accessibilityLabel(ticket.stateLabel)
  }
}

/// One ASCII diagram in monospace, scrolling sideways so wide art never wraps.
struct StandupDiagramView: View {
  let diagram: StandupDiagram

  var body: some View {
    ScrollView(.horizontal) {
      Text(diagram.text.trimmingCharacters(in: .newlines))
        .font(.system(.caption, design: .monospaced))
        .fixedSize(horizontal: true, vertical: false)
        .textSelection(.enabled)
        .padding(.vertical, 4)
    }
    .accessibilityIdentifier("standup.diagram.\(diagram.name)")
  }
}

/// A report's or ticket's diagrams, one section each, headed by the file name.
struct StandupDiagramSections: View {
  let diagrams: [StandupDiagram]

  var body: some View {
    ForEach(diagrams) { diagram in
      Section {
        StandupDiagramView(diagram: diagram)
      } header: {
        Text(diagram.name).font(.caption.monospaced()).textCase(nil)
      }
    }
  }
}

/// Files the Mac couldn't read, if any.
struct StandupWarnings: View {
  let warnings: [String]

  var body: some View {
    if !warnings.isEmpty {
      Section("Warnings") {
        ForEach(warnings, id: \.self) { warning in
          Label(warning, systemImage: "exclamationmark.triangle")
            .font(.footnote)
            .foregroundStyle(.orange)
        }
      }
      .accessibilityIdentifier("standup.warnings")
    }
  }
}
