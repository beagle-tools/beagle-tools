import Foundation

// The RCA JSON `beagle serve` answers (docs/serve-api.md, "RCA"): the list, one RCA's manifest
// entry with its sections and diagram names, a section's Markdown and a diagram. Keys arrive in
// snake_case and are decoded with `.convertFromSnakeCase`; timestamps stay RFC 3339 strings.
//
// Every enum decodes a value it doesn't know (a newer server) as `.unknown` instead of failing the
// whole response.

/// How bad an incident is; its declaration order is the TUI's, worst first.
nonisolated enum RcaSeverity: String, Decodable, Sendable, CaseIterable {
  case critical, high, medium, low, info, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// Where an investigation is; its declaration order is the workflow's.
nonisolated enum RcaStatus: String, Decodable, Sendable, CaseIterable {
  case investigating, fixing, review, agent
  case finalReview = "final-review"
  case finished, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }

  /// Verified and closed.
  var isClosed: Bool { self == .finished }
}

/// One RCA's screen, by its id (`2026-05-12-checkout-timeouts`, also its folder name on the Mac).
nonisolated struct RcaRoute: Hashable, Sendable {
  let id: String

  /// The path of `GET /v1/rca/{id}`.
  var segments: [String] { ["v1", "rca", id] }
}

/// One section's screen: the RCA, the section's file stem and its tab title.
nonisolated struct RcaSectionRoute: Hashable, Sendable {
  let id: String
  /// The file stem (`root-cause`).
  let name: String
  /// The tab title (`Root Cause`), for the navigation bar before it loads.
  let title: String
}

/// `GET /v1/rca`: what `beagle rca list --json` prints for active and archived workspaces, the
/// folders that failed to load, and any warnings.
nonisolated struct RcaList: Decodable, Equatable, Sendable {
  let rcas: [RcaRow]
  let broken: [RcaBroken]
  let warnings: [String]

  /// The RCAs on the sidebar, in the server's order.
  var active: [RcaRow] { rcas.filter { !$0.archived } }
  /// The RCAs moved to the archive, in the server's order.
  var archived: [RcaRow] { rcas.filter(\.archived) }
}

/// One RCA, as the list shows it (and as the head of `RcaDetail`).
nonisolated struct RcaRow: Decodable, Equatable, Sendable, Identifiable {
  let id: String
  let title: String
  let severity: RcaSeverity
  let status: RcaStatus
  /// When the investigation was opened (RFC 3339).
  let created: String
  /// When the workspace last changed, if tracked.
  let updated: String?
  /// Services, hosts or queues involved.
  let systems: [String]
  let tags: [String]
  /// The fix PRs, as URLs.
  let prs: [String]
  /// Whether it is on the public postmortem site.
  let published: Bool
  let publishedAt: String?
  /// Whether it is in the archive rather than the sidebar.
  let archived: Bool

  var route: RcaRoute { RcaRoute(id: id) }
}

/// A folder under `rcas/` that failed to load.
nonisolated struct RcaBroken: Decodable, Equatable, Sendable, Identifiable {
  /// The folder's name.
  let dir: String
  /// Why it failed: `rca.toml: missing field ...`.
  let reason: String

  var id: String { dir }
}

/// `GET /v1/rca/{id}`: the list's entry, tickets, every section with whether it is written, and
/// the diagrams' file names.
nonisolated struct RcaDetail: Decodable, Equatable, Sendable {
  let rca: RcaRow
  /// Tracking tickets, as URLs.
  let tickets: [String]
  /// Every section in the TUI's tab order, written or not.
  let sections: [RcaSectionInfo]
  /// Diagram file names (`01-request-path.txt`), in order; `n` in `rcaDiagram(id:n:)`
  /// is the 1-based index into this.
  let diagrams: [String]

  /// The sections that have been written, in tab order.
  var written: [RcaSectionInfo] { sections.filter(\.present) }
}

/// One section's tab: its file stem, its title and whether its file exists.
nonisolated struct RcaSectionInfo: Decodable, Equatable, Hashable, Sendable, Identifiable {
  /// The file stem (`root-cause`); what `rcaSection(id:name:)` takes.
  let name: String
  /// The TUI's tab title (`Root Cause`; `remediation` is `Fix`).
  let title: String
  let present: Bool

  var id: String { name }
}

/// `GET /v1/rca/{id}/sections/{name}`: one section's Markdown.
nonisolated struct RcaSection: Decodable, Equatable, Sendable {
  /// The RCA's id.
  let id: String
  let name: String
  let title: String
  let markdown: String
}

/// `GET /v1/rca/{id}/diagrams/{n}`: one ASCII diagram; `text` is the art with any colour codes
/// removed (`ansi` is not read).
nonisolated struct RcaDiagram: Decodable, Equatable, Sendable {
  /// The file name, e.g. `01-request-path.txt`.
  let name: String
  let text: String
}
