import BeagleAPI
import BeagleUI
import SwiftUI

/// Every standup report, newest first, like `beagle standup list`.
///
/// A row pushes a ``StandupRoute``; the screen it opens is declared by Standup's root view.
struct StandupListView: View {
  let api: BeagleAPI
  @State private var remote = Remote<StandupList>()

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      if list.reports.isEmpty {
        StandupEmptyView()
      } else {
        List(list.reports) { row in
          NavigationLink(value: row.route) {
            StandupRowView(row: row)
          }
          .accessibilityIdentifier("standup.row.\(row.date)")
        }
        .accessibilityIdentifier("standup.list")
      }
    }
    .navigationTitle("Standups")
    .autoRefresh(load)
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.standups() })
  }
}

/// One report: weekday and date, the headline, since and how many tickets.
struct StandupRowView: View {
  let row: StandupRow

  /// `Friday`, from `2026-11-20`; nil for a date that doesn't parse.
  nonisolated static func weekday(_ date: String) -> String? {
    let parts = date.split(separator: "-").compactMap { Int($0) }
    guard parts.count == 3 else { return nil }
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "UTC") ?? .gmt
    let components = DateComponents(year: parts[0], month: parts[1], day: parts[2])
    guard components.isValidDate(in: calendar), let day = calendar.date(from: components)
    else { return nil }
    let formatter = DateFormatter()
    formatter.calendar = calendar
    formatter.timeZone = calendar.timeZone
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.dateFormat = "EEEE"
    return formatter.string(from: day)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        Text([Self.weekday(row.date), row.date].compactMap { $0 }.joined(separator: " · "))
          .font(.subheadline.monospaced())
          .lineLimit(1)
        Spacer()
        Text(StandupFacts.tickets(row.tickets)).font(.caption).foregroundStyle(.secondary)
      }
      Text(row.title ?? "No headline yet")
        .font(.headline)
        .foregroundStyle(row.title == nil ? .secondary : .primary)
        .lineLimit(2)
      if let since = StandupFacts.since(row.since) {
        Text(since).font(.caption).foregroundStyle(.secondary)
      }
    }
    .padding(.vertical, 2)
  }
}

/// No reports yet: how they get made.
struct StandupEmptyView: View {
  /// How a report gets made, for this screen and the root's "no standups yet".
  static let howReportsAreMade =
    "Write one on your Mac with `beagle standup new`, or let the daily-standup job write it; "
    + "`beagle standup done` tells this phone it's ready."

  var body: some View {
    ContentUnavailableView(
      "No standups yet", systemImage: "person.3",
      description: Text(Self.howReportsAreMade)
    )
    .accessibilityIdentifier("standup.empty")
  }
}
