import BeagleAPI
import BeagleUI
import SwiftUI

/// One standup report, like the `beagle standup` TUI: the day and headline, the overview with its
/// diagrams pinned on top, then the tickets most active first, each a tap away from its write-up.
///
/// It loads `GET /v1/standup/{date}` (or `latest`) and refreshes itself. Read-only.
struct StandupReportView: View {
  let api: BeagleAPI
  let route: StandupRoute
  @State private var remote = Remote<StandupReport>()
  /// The server answered 404: no report for this date (or none at all, for `latest`).
  @State private var missing = false

  /// Whether `error` is the server's 404 for a date with no report.
  nonisolated static func isMissing(_ error: Error) -> Bool {
    if case .server(status: 404, _, _) = error as? APIError { return true }
    return false
  }

  var body: some View {
    content
      .navigationTitle(remote.value?.date ?? (route == .latest ? "Standup" : route.date))
      .navigationBarTitleDisplayMode(.inline)
      .autoRefresh(load)
  }

  @ViewBuilder private var content: some View {
    if missing && remote.value == nil {
      StandupMissingView(route: route, retry: load)
    } else {
      RemoteContent(remote: remote, retry: load) { report in
        StandupReportList(report: report)
      }
    }
  }

  private func load() async {
    let result = await Remote.fetch { try await api.standup(date: route.date) }
    switch result {
    case .failure(let error): missing = Self.isMissing(error)
    case .success: missing = false
    case nil: break
    }
    remote.apply(result)
  }
}

/// A loaded report: header, Overview, Tickets, then any warnings.
struct StandupReportList: View {
  let report: StandupReport

  var body: some View {
    List {
      Section {
        VStack(alignment: .leading, spacing: 6) {
          Text(StandupFacts.day(report))
            .font(.subheadline.monospaced())
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("standup.day")
          if let title = report.title {
            Text(title).font(.headline).accessibilityIdentifier("standup.title")
          }
          HStack {
            if let since = StandupFacts.since(report.since) {
              Text(since)
            }
            Text(StandupFacts.tickets(report.tickets.count))
          }
          .font(.caption)
          .foregroundStyle(.secondary)
          if !report.tickets.isEmpty {
            StandupCounts(tickets: report.tickets)
          }
        }
        .textSelection(.enabled)
      }
      Section("Overview") {
        if report.overview.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
          Label("No overview yet", systemImage: "hourglass").foregroundStyle(.secondary)
        } else {
          MarkdownView(text: report.overview)
            .accessibilityIdentifier("standup.overview")
        }
      }
      StandupDiagramSections(diagrams: report.diagrams)
      Section("Tickets") {
        if report.tickets.isEmpty {
          Text("No tickets in this report").foregroundStyle(.secondary)
        }
        ForEach(report.tickets) { ticket in
          NavigationLink(value: StandupTicketRoute(date: report.date, id: ticket.id)) {
            StandupTicketRow(ticket: ticket)
          }
          .accessibilityIdentifier("standup.ticket.\(ticket.id)")
        }
      }
      StandupWarnings(warnings: report.warnings)
    }
    .accessibilityIdentifier("standup.report")
  }
}

/// The TUI's header line of state counts: `● In Progress 1  ● In Review 2`.
private struct StandupCounts: View {
  let tickets: [StandupTicket]

  var body: some View {
    let counts = StandupFacts.counts(tickets)
    ScrollView(.horizontal) {
      HStack(spacing: 10) {
        ForEach(counts, id: \.label) { entry in
          HStack(spacing: 4) {
            Circle().fill(entry.kind.color).frame(width: 7, height: 7)
            Text("\(entry.label) \(entry.count)")
          }
          .font(.caption2)
          .foregroundStyle(.secondary)
        }
      }
    }
    .scrollIndicators(.hidden)
  }
}

/// One ticket in the report: state dot and word, id, title and the systems it touched.
struct StandupTicketRow: View {
  let ticket: StandupTicket

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        Text(ticket.id).font(.subheadline.monospaced()).lineLimit(1)
        Spacer()
        StandupStateBadge(ticket: ticket)
      }
      Text(ticket.title).font(.headline).lineLimit(2)
      if !ticket.systems.isEmpty {
        Label(ticket.systems.joined(separator: " · "), systemImage: "square.stack.3d.up")
          .font(.caption)
          .foregroundStyle(.secondary)
          .lineLimit(1)
      }
    }
    .padding(.vertical, 2)
  }
}

/// A 404: no report for that date, or (for `latest`) no reports at all, with how they're made.
struct StandupMissingView: View {
  let route: StandupRoute
  let retry: () async -> Void

  var body: some View {
    ContentUnavailableView {
      Label(
        route == .latest ? "No standups yet" : "No such report",
        systemImage: "person.3")
    } description: {
      if route == .latest {
        Text(
          "Write one on your Mac with `beagle standup new`, or let the daily-standup job write it; "
            + "`beagle standup done` tells this phone it's ready.")
      } else {
        Text("Your Mac has no standup report for \(route.date).")
      }
    } actions: {
      Button("Try again") { Task { await retry() } }
    }
    .accessibilityIdentifier("standup.missing")
  }
}
