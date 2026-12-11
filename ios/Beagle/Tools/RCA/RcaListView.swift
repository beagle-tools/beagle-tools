import BeagleAPI
import BeagleUI
import SwiftUI

/// Every RCA in the TUI sidebar's order (active first, open before finished, then severity, then
/// newest), with the Archived toggle listing the archive instead, and any folder the Mac couldn't
/// read noted at the bottom.
///
/// A row pushes an ``RcaRoute``; the screen it opens is declared by RCA's root view.
struct RcaListView: View {
  let api: BeagleAPI
  @State private var remote = Remote<RcaList>()
  @State private var archived = false

  /// The RCAs of one group, in the server's order.
  nonisolated struct Bucket: Equatable {
    let title: String
    let rows: [RcaRow]
  }

  /// The active RCAs as Open and Finished, or the archive as one group; empty groups are left out.
  nonisolated static func groups(_ list: RcaList, archived: Bool) -> [Bucket] {
    let groups =
      archived
      ? [Bucket(title: "Archived", rows: list.archived)]
      : [
        Bucket(title: "Open", rows: list.active.filter { !$0.status.isClosed }),
        Bucket(title: "Finished", rows: list.active.filter(\.status.isClosed)),
      ]
    return groups.filter { !$0.rows.isEmpty }
  }

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      let groups = Self.groups(list, archived: archived)
      if groups.isEmpty && list.broken.isEmpty && list.warnings.isEmpty {
        empty
      } else {
        List {
          ForEach(groups, id: \.title) { group in
            Section {
              ForEach(group.rows) { row in
                NavigationLink(value: row.route) { RcaRowView(row: row) }
                  .accessibilityIdentifier("rca.row.\(row.id)")
              }
            } header: {
              Text("\(group.title) · \(group.rows.count)")
            }
          }
          if !list.broken.isEmpty || !list.warnings.isEmpty {
            Section {
              ForEach(list.broken) { broken in
                Label {
                  Text("\(broken.dir): \(broken.reason)")
                } icon: {
                  Image(systemName: "exclamationmark.triangle")
                }
              }
              ForEach(list.warnings, id: \.self) { warning in
                Label(warning, systemImage: "exclamationmark.triangle")
              }
            } header: {
              Text("Couldn't read")
            }
            .font(.footnote)
            .foregroundStyle(.orange)
            .accessibilityIdentifier("rca.broken")
          }
        }
        .accessibilityIdentifier("rca.list")
      }
    }
    .navigationTitle(archived ? "RCA archive" : "RCA")
    .toolbar {
      Toggle(isOn: $archived) {
        Label("Archived", systemImage: "archivebox")
      }
      .toggleStyle(.button)
      .accessibilityIdentifier("rca.archived")
    }
    .autoRefresh(load)
  }

  @ViewBuilder private var empty: some View {
    if archived {
      ContentUnavailableView(
        "Nothing archived", systemImage: "archivebox",
        description: Text("Finished RCAs move here with `beagle rca archive` on your Mac."))
    } else {
      ContentUnavailableView(
        "No RCAs", systemImage: "stethoscope",
        description: Text(
          "Start one on your Mac with `beagle rca new <id> --title \"What broke\"`."))
    }
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.rcas() })
  }
}

/// One RCA: severity badge, status, when it was opened, the title and its systems.
struct RcaRowView: View {
  let row: RcaRow

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        RcaSeverityBadge(severity: row.severity)
        RcaStatusBadge(status: row.status)
        Spacer()
        if let when = ago(row.created) {
          Text(when).font(.caption).foregroundStyle(.secondary)
        }
      }
      Text(row.title).font(.headline).lineLimit(2)
      if !row.systems.isEmpty {
        Label(row.systems.joined(separator: " · "), systemImage: "square.stack.3d.up")
          .font(.caption)
          .foregroundStyle(.secondary)
          .lineLimit(1)
      }
    }
    .padding(.vertical, 2)
  }
}

#if DEBUG
  #Preview {
    let rows = [
      RcaRow(
        id: "2026-12-01-queue-backlog", title: "Job queue backlog after a worker deploy",
        severity: .critical, status: .investigating, created: "2026-12-01T09:12:00Z",
        updated: nil, systems: ["worker", "job-queue"], tags: [], prs: [], published: false,
        publishedAt: nil, archived: false),
      RcaRow(
        id: "2026-05-12-checkout-timeouts", title: "Checkout timeouts during a config rollout",
        severity: .high, status: .finished, created: "2026-05-12T14:03:00Z", updated: nil,
        systems: ["checkout-api"], tags: [], prs: [], published: true, publishedAt: nil,
        archived: false),
    ]
    let list = RcaList(rcas: rows, broken: [], warnings: [])
    List {
      ForEach(RcaListView.groups(list, archived: false), id: \.title) { group in
        Section(group.title) {
          ForEach(group.rows) { RcaRowView(row: $0) }
        }
      }
    }
  }
#endif
