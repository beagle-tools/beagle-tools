import Foundation

// The rex JSON `beagle serve` answers (docs/serve-api.md, "Rex"): what an agent in a Rex terminal
// session last pushed. Keys arrive in snake_case and are decoded with `.convertFromSnakeCase`;
// `time` stays an RFC 3339 string, like scout's timestamps.

/// What a Rex event is about, as in its push's `beagle.kind`.
///
/// Unknown values (a newer server) decode as `.unknown` instead of failing the whole response.
nonisolated enum RexEventKind: String, Decodable, Sendable, CaseIterable {
  case blocked, done, notification, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// `GET /v1/rex/events[?session=]`: the latest events, newest first (at most 50).
nonisolated struct RexEventList: Decodable, Equatable, Sendable {
  let events: [RexEvent]
}

/// One push-worthy moment in a Rex session: an agent finished, or needs you.
nonisolated struct RexEvent: Decodable, Equatable, Sendable, Identifiable {
  let id: String
  /// RFC 3339, UTC.
  let time: String
  let kind: RexEventKind
  /// The Rex session id, e.g. `session:01a251ad-…`.
  let session: String
  let sessionName: String
  /// The tab the agent runs in; empty when Rex doesn't say.
  let tab: String
  let title: String
  let subtitle: String
  let body: String
}
