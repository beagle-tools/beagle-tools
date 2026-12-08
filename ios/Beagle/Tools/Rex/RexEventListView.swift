import BeagleAPI
import BeagleUI
import SwiftUI

/// The latest pushes from agents in Rex sessions, newest first; one session's when `session` is
/// set (a tapped notification opens that).
struct RexEventListView: View {
  let api: BeagleAPI
  let session: String?
  @State private var remote = Remote<RexEventList>()
  /// The events whose body is shown in full.
  @State private var expanded: Set<String> = []

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      let events = list.events.filter { session == nil || $0.session == session }
      if events.isEmpty {
        ContentUnavailableView(
          "No events yet", systemImage: "terminal",
          description: Text(
            "When an agent in a Rex session finishes or needs you, it shows up here."))
      } else {
        List(events) { event in
          RexEventRow(
            event: event, showsSession: session == nil, expanded: expanded.contains(event.id)
          )
          .contentShape(Rectangle())
          .onTapGesture { toggle(event.id) }
          .accessibilityIdentifier("rex.event.\(event.id)")
        }
        .accessibilityIdentifier("rex.events")
      }
    }
    .navigationTitle(title)
    .autoRefresh(load)
  }

  /// "Rex", or the session's name once its events load (its id until then).
  private var title: String {
    guard let session else { return "Rex" }
    return remote.value?.events.first { $0.session == session }?.sessionName ?? session
  }

  private func toggle(_ id: String) {
    if expanded.remove(id) == nil { expanded.insert(id) }
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.rexEvents(session: session) })
  }
}

struct RexEventRow: View {
  let event: RexEvent
  let showsSession: Bool
  let expanded: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(alignment: .firstTextBaseline) {
        RexKindBadge(kind: event.kind)
        if showsSession {
          Text(event.sessionName).font(.headline).lineLimit(1)
        }
        Spacer()
        if let when = ago(event.time) {
          Text(when).font(.caption).foregroundStyle(.secondary)
        }
      }
      if !event.title.isEmpty {
        Text(event.title).font(showsSession ? .subheadline : .headline)
      }
      if let place = place {
        Text(place).font(.caption).foregroundStyle(.secondary)
      }
      if !event.body.isEmpty {
        Text(event.body)
          .font(.system(.footnote, design: .monospaced))
          .lineLimit(expanded ? nil : 3)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(8)
          .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
          .textSelection(.enabled)
      }
    }
    .padding(.vertical, 2)
  }

  /// The subtitle and tab, when Rex sent them.
  private var place: String? {
    let parts = [event.subtitle, event.tab.isEmpty ? "" : "tab \(event.tab)"].filter {
      !$0.isEmpty
    }
    return parts.isEmpty ? nil : parts.joined(separator: " · ")
  }
}

/// "needs you", "done" or "notification", coloured like the TUIs.
struct RexKindBadge: View {
  let kind: RexEventKind

  var body: some View {
    Text(kind.label)
      .font(.caption.bold())
      .foregroundStyle(kind.color)
      .padding(.horizontal, 6)
      .padding(.vertical, 2)
      .background(kind.color.opacity(0.15), in: Capsule())
  }
}

extension RexEventKind {
  var label: String {
    switch self {
    case .blocked: "needs you"
    case .done: "done"
    case .notification: "notification"
    case .unknown: "event"
    }
  }

  var color: Color {
    switch self {
    case .blocked: .red
    case .done: .green
    case .notification: .blue
    case .unknown: .secondary
    }
  }
}
