import BeagleAPI
import BeagleUI
import SwiftUI

/// Every recap, grouped by state (drafts, open, merged, closed), like `beagle recap list`; the
/// Archived toggle lists the archive instead.
///
/// A row pushes a ``RecapRoute``; the screen it opens is declared by Recap's root view.
struct RecapListView: View {
  let api: BeagleAPI
  @State private var remote = Remote<RecapList>()
  @State private var archived = false

  /// The recaps of one state, in the server's order.
  nonisolated struct Section: Equatable {
    let state: RecapState
    let rows: [RecapRow]
  }

  /// The recaps grouped by state in the TUI's order (drafts, open, merged, closed, then any
  /// state from a newer server); empty states are left out.
  nonisolated static func sections(_ rows: [RecapRow]) -> [Section] {
    RecapState.allCases.compactMap { state in
      let members = rows.filter { $0.state == state }
      return members.isEmpty ? nil : Section(state: state, rows: members)
    }
  }

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      if list.recaps.isEmpty && list.warnings.isEmpty {
        empty
      } else {
        List {
          if !list.warnings.isEmpty {
            SwiftUI.Section("Warnings") {
              ForEach(list.warnings, id: \.self) { warning in
                Label(warning, systemImage: "exclamationmark.triangle")
                  .font(.footnote)
                  .foregroundStyle(.orange)
              }
            }
            .accessibilityIdentifier("recap.warnings")
          }
          ForEach(Self.sections(list.recaps), id: \.state) { section in
            SwiftUI.Section {
              ForEach(section.rows) { row in
                NavigationLink(value: row.route) {
                  RecapRowView(row: row)
                }
                .accessibilityIdentifier("recap.row.\(row.id)")
              }
            } header: {
              Text("\(section.state.title) · \(section.rows.count)")
            }
          }
        }
        .accessibilityIdentifier("recap.list")
      }
    }
    .navigationTitle(archived ? "Recap archive" : "Recap")
    .toolbar {
      Toggle(isOn: $archived) {
        Label("Archived", systemImage: "archivebox")
      }
      .toggleStyle(.button)
      .accessibilityIdentifier("recap.archived")
    }
    .onChange(of: archived) {
      remote = Remote()
      Task { await load() }
    }
    .autoRefresh(load)
  }

  @ViewBuilder private var empty: some View {
    if archived {
      ContentUnavailableView(
        "Nothing archived", systemImage: "archivebox",
        description: Text("Merged recaps are archived on your Mac a day after they merge."))
    } else {
      ContentUnavailableView(
        "No recaps", systemImage: "doc.text.magnifyingglass",
        description: Text(
          "Recap a PR on your Mac with `beagle recap new acme/widgets#42`."))
    }
  }

  private func load() async {
    let shelf = archived
    let result = await Remote.fetch { try await api.recaps(archived: shelf) }
    // A toggle while this was in flight asked for the other shelf: drop this answer.
    guard shelf == archived else { return }
    remote.apply(result)
  }
}

/// One recap: state glyph, `owner/repo#n`, when it was opened, the title and the ticket.
struct RecapRowView: View {
  let row: RecapRow

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        Image(systemName: row.state.systemImage)
          .foregroundStyle(row.state.color)
          .font(.caption)
          .accessibilityLabel(row.state.title)
        Text(row.label).font(.subheadline.monospaced()).lineLimit(1)
        Spacer()
        if let when = ago(row.created) {
          Text(when).font(.caption).foregroundStyle(.secondary)
        }
      }
      Text(row.title).font(.headline).lineLimit(2)
      if let ticket = row.ticket {
        Label(ticket, systemImage: "ticket")
          .font(.caption.monospaced())
          .foregroundStyle(.secondary)
      }
    }
    .padding(.vertical, 2)
  }
}

#if DEBUG
  #Preview {
    let rows = [
      RecapRow(
        id: "widgets-44", repo: "acme/widgets", number: 44,
        title: "ABC-130: draft the retry dashboard", state: .draft, ticket: "ABC-130",
        created: "2026-11-20T10:00:00Z", url: "https://github.com/acme/widgets/pull/44"),
      RecapRow(
        id: "widgets-42", repo: "acme/widgets", number: 42,
        title: "ABC-123: retry webhook deliveries", state: .open, ticket: "ABC-123",
        created: "2026-11-18T15:20:00Z", url: "https://github.com/acme/widgets/pull/42"),
      RecapRow(
        id: "docs-site-7", repo: "acme/docs-site", number: 7,
        title: "Fix broken links in the guide", state: .merged, ticket: nil,
        created: "2026-11-10T08:00:00Z", url: "https://github.com/acme/docs-site/pull/7"),
    ]
    List {
      ForEach(RecapListView.sections(rows), id: \.state) { section in
        Section(section.state.title) {
          ForEach(section.rows) { RecapRowView(row: $0) }
        }
      }
    }
  }
#endif
