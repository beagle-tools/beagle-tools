import BeagleAPI
import BeagleUI
import SwiftUI

/// Tandem's review queue: every queued PR, grouped by stage (ready first), like
/// `beagle tandem list`.
///
/// A row pushes a ``TandemPRRoute``; the screen it opens is declared by Tandem's root view.
struct TandemQueueView: View {
  let api: BeagleAPI
  @State private var remote = Remote<TandemQueue>()

  /// The rows of one queue section, in the server's order.
  nonisolated struct Section: Equatable {
    let stage: TandemStage
    let rows: [TandemQueueRow]
  }

  /// The queue grouped by stage (merged and closed share a section), in the order the sections
  /// first appear; the server already lists ready first.
  nonisolated static func sections(_ rows: [TandemQueueRow]) -> [Section] {
    var order: [TandemStage] = []
    var grouped: [TandemStage: [TandemQueueRow]] = [:]
    for row in rows {
      let stage = row.stage.section
      if grouped[stage] == nil { order.append(stage) }
      grouped[stage, default: []].append(row)
    }
    return order.map { Section(stage: $0, rows: grouped[$0] ?? []) }
  }

  var body: some View {
    RemoteContent(remote: remote, retry: load) { queue in
      if queue.prs.isEmpty {
        ContentUnavailableView(
          "No PRs in the queue", systemImage: "arrow.triangle.pull",
          description: Text(
            "Queue a PR for review on your Mac with `beagle tandem add acme/widgets#42`."))
      } else {
        List {
          ForEach(Self.sections(queue.prs), id: \.stage) { section in
            SwiftUI.Section(section.stage.title) {
              ForEach(section.rows) { row in
                NavigationLink(value: row.route) {
                  TandemQueueRowView(row: row)
                }
                .accessibilityIdentifier("tandem.pr.\(row.id)")
              }
            }
          }
        }
        .accessibilityIdentifier("tandem.queue")
      }
    }
    .navigationTitle("Tandem")
    .autoRefresh(load)
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.tandemQueue() })
  }
}

/// One queued PR: `owner/repo#n`, its title, verdict, open comments and when it was requested.
struct TandemQueueRowView: View {
  let row: TandemQueueRow

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        Image(systemName: row.stage.systemImage)
          .foregroundStyle(row.stage.color)
          .font(.caption)
          .accessibilityLabel(row.stage.rawValue)
        Text(row.id).font(.subheadline.monospaced()).lineLimit(1)
        Spacer()
        if let when = ago(row.startedAt ?? row.requestedAt) {
          Text(when).font(.caption).foregroundStyle(.secondary)
        }
      }
      Text(row.title ?? "Fetching details…")
        .font(.headline)
        .foregroundStyle(row.title == nil ? .secondary : .primary)
        .lineLimit(2)
      HStack(spacing: 8) {
        if let verdict = row.verdict {
          TandemVerdictBadge(verdict: verdict)
        }
        if row.openComments > 0 {
          Label("\(row.openComments) open", systemImage: "text.bubble")
            .font(.caption)
            .foregroundStyle(.secondary)
        }
        if row.approved {
          Label("approved", systemImage: "checkmark.seal")
            .font(.caption)
            .foregroundStyle(.green)
        }
      }
      if row.stage == .failed, let error = row.error {
        Text(error)
          .font(.footnote)
          .foregroundStyle(.red)
          .lineLimit(2)
          .accessibilityIdentifier("tandem.error.\(row.id)")
      }
    }
    .padding(.vertical, 2)
  }
}

#if DEBUG
  #Preview {
    let rows = [
      TandemQueueRow(
        repo: "acme/widgets", number: 42, title: "ABC-123: retry webhook deliveries",
        stage: .ready, verdict: .withSuggestions, openComments: 2,
        requestedAt: "2026-11-19T08:00:00Z", startedAt: "2026-11-19T08:01:00Z", approved: false,
        error: nil),
      TandemQueueRow(
        repo: "acme/docs-site", number: 7, title: nil, stage: .queued, verdict: nil,
        openComments: 0, requestedAt: "2026-11-19T09:30:00Z", startedAt: nil, approved: false,
        error: nil),
      TandemQueueRow(
        repo: "acme/widgets", number: 40, title: "Drop the legacy cache", stage: .failed,
        verdict: nil, openComments: 0, requestedAt: "2026-11-18T15:00:00Z", startedAt: nil,
        approved: false, error: "agent exited 1: rate limited"),
    ]
    List {
      ForEach(TandemQueueView.sections(rows), id: \.stage) { section in
        Section(section.stage.title) {
          ForEach(section.rows) { TandemQueueRowView(row: $0) }
        }
      }
    }
  }
#endif
