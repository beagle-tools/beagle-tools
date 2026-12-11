import Foundation

// The standup JSON `beagle serve` answers (docs/serve-api.md, "Standup"): the list of reports and
// one report with its overview, diagrams and tickets. Keys arrive in snake_case and are decoded with
// `.convertFromSnakeCase`; dates stay strings (`YYYY-MM-DD`, RFC 3339).

/// A ticket's workflow state, bucketed the way the `beagle standup` TUI colours it.
///
/// Its declaration order is the TUI's "most active first". A bucket this app doesn't know (a newer
/// server) decodes as `.other` instead of failing the whole report.
nonisolated enum StandupStateKind: String, Decodable, Sendable, CaseIterable {
  case progress, review, blocked, done, todo, other

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .other
  }
}

/// One report's screen: a date (`2026-11-20`) or `latest`.
nonisolated struct StandupRoute: Hashable, Sendable {
  /// The newest report, whatever its date.
  static let latest = StandupRoute(date: "latest")

  let date: String

  /// The path of `GET /v1/standup/{date}`.
  var segments: [String] { ["v1", "standup", date] }
}

/// The list of every report, newest first.
nonisolated struct StandupListRoute: Hashable, Sendable {}

/// One ticket's write-up in a report, by the report's real date (never `latest`) and the ticket's id.
nonisolated struct StandupTicketRoute: Hashable, Sendable {
  let date: String
  let id: String
}

/// `GET /v1/standup`: the rows `beagle standup list --json` prints, newest first.
nonisolated struct StandupList: Decodable, Equatable, Sendable {
  let reports: [StandupRow]
}

/// One report, as the list shows it.
nonisolated struct StandupRow: Decodable, Equatable, Sendable, Identifiable {
  /// `YYYY-MM-DD`.
  let date: String
  /// The headline; `nil` before the agent has written one.
  let title: String?
  /// The previous standup's date.
  let since: String?
  /// How many tickets it covers.
  let tickets: Int

  var id: String { date }
  var route: StandupRoute { StandupRoute(date: date) }
}

/// `GET /v1/standup/{date}`: the overview, its diagrams and the tickets, most active first.
nonisolated struct StandupReport: Decodable, Equatable, Sendable {
  /// `YYYY-MM-DD`, also for `latest`.
  let date: String
  /// `Friday`.
  let weekday: String
  /// The headline; `nil` before the agent has written one.
  let title: String?
  /// The previous standup's date.
  let since: String?
  /// When the report was scaffolded (RFC 3339).
  let created: String?
  /// The big picture (Markdown), read first.
  let overview: String
  let diagrams: [StandupDiagram]
  /// Most active first, as in the TUI.
  let tickets: [StandupTicket]
  /// Files in the report the Mac couldn't read.
  let warnings: [String]

  /// The ticket with this id, if the report has it.
  func ticket(_ id: String) -> StandupTicket? { tickets.first { $0.id == id } }
}

/// One ticket's part of a report.
nonisolated struct StandupTicket: Decodable, Equatable, Sendable, Identifiable {
  /// The tracker's key, e.g. `ABC-123`.
  let id: String
  let title: String
  /// The ticket in the tracker.
  let url: String?
  /// The tracker's workflow state, e.g. `In Review`.
  let state: String?
  let stateKind: StandupStateKind
  /// Systems it touched.
  let systems: [String]
  /// Its PRs' URLs.
  let prs: [String]
  /// The write-up (Markdown); empty before the agent has written it.
  let summary: String
  let diagrams: [StandupDiagram]
}

/// One ASCII diagram; `text` is the art with any colour codes removed (`ansi` is not read).
nonisolated struct StandupDiagram: Decodable, Equatable, Sendable, Identifiable {
  /// The file name without `.txt`, e.g. `01-flow`.
  let name: String
  let text: String

  var id: String { name }
}
