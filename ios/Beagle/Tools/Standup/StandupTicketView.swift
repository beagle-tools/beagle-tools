import BeagleAPI
import BeagleUI
import SwiftUI

/// One ticket's part of a report: its state, title, systems and links to the ticket and its PRs,
/// then the write-up and its diagrams.
///
/// It re-reads the report (`GET /v1/standup/{date}`) so it refreshes like the report does.
struct StandupTicketView: View {
  let api: BeagleAPI
  let route: StandupTicketRoute
  @State private var remote = Remote<StandupReport>()

  var body: some View {
    RemoteContent(remote: remote, retry: load) { report in
      if let ticket = report.ticket(route.id) {
        StandupTicketDetail(ticket: ticket)
      } else {
        ContentUnavailableView(
          "No such ticket", systemImage: "ticket",
          description: Text("The \(route.date) report no longer has \(route.id)."))
      }
    }
    .navigationTitle(route.id)
    .navigationBarTitleDisplayMode(.inline)
    .autoRefresh(load)
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.standup(date: route.date) })
  }
}

/// A loaded ticket: header and links, the Markdown write-up, then each diagram.
struct StandupTicketDetail: View {
  let ticket: StandupTicket

  var body: some View {
    List {
      Section {
        VStack(alignment: .leading, spacing: 6) {
          HStack {
            Text(ticket.id)
              .font(.subheadline.monospaced())
              .foregroundStyle(.secondary)
              .accessibilityIdentifier("standup.ticket.id")
            Spacer()
            StandupStateBadge(ticket: ticket)
          }
          Text(ticket.title).font(.headline).accessibilityIdentifier("standup.ticket.title")
          if !ticket.systems.isEmpty {
            Label(ticket.systems.joined(separator: " · "), systemImage: "square.stack.3d.up")
              .font(.caption)
              .foregroundStyle(.secondary)
          }
        }
        .textSelection(.enabled)
        if let link = ticket.url.flatMap(URL.init(string:)) {
          Link(destination: link) { Label("Open \(ticket.id)", systemImage: "ticket") }
            .accessibilityIdentifier("standup.ticket.link")
        }
        ForEach(ticket.prs, id: \.self) { pr in
          if let link = URL(string: pr) {
            Link(destination: link) {
              Label(StandupFacts.prLabel(pr), systemImage: "arrow.triangle.pull")
            }
            .accessibilityIdentifier("standup.ticket.pr")
          }
        }
      }
      Section("Write-up") {
        if ticket.summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
          Label("No write-up yet", systemImage: "hourglass")
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("standup.ticket.empty")
        } else {
          MarkdownView(text: ticket.summary)
            .accessibilityIdentifier("standup.ticket.summary")
        }
      }
      StandupDiagramSections(diagrams: ticket.diagrams)
    }
    .accessibilityIdentifier("standup.ticketView")
  }
}
