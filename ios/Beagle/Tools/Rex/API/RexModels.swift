import Foundation

// The rex JSON `beagle serve` answers (docs/serve-api.md, "Rex"): where each Rex terminal session
// stands. Keys arrive in snake_case and are decoded with `.convertFromSnakeCase`; `time` stays an
// RFC 3339 string, like scout's timestamps.

/// Where a Rex session's agent stands: done, or waiting on you.
///
/// Unknown values (a newer server) decode as `.unknown` instead of failing the whole response.
nonisolated enum RexSessionState: String, Decodable, Sendable, CaseIterable {
  case blocked, done, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// `GET /v1/rex/sessions`: the sessions whose agent is done or needs you, newest first.
///
/// Sessions whose agent is back at work are left out by the server.
nonisolated struct RexSessionList: Decodable, Equatable, Sendable {
  let sessions: [RexSession]
}

/// One Rex session's latest state, from its agent's last push.
nonisolated struct RexSession: Decodable, Equatable, Sendable, Identifiable {
  /// The Rex session id, e.g. `session:01a251ad-…`.
  let session: String
  let sessionName: String
  /// The tab the agent runs in; empty when Rex doesn't say.
  let tab: String
  let state: RexSessionState
  /// RFC 3339, UTC: when the session got to this state.
  let time: String
  let title: String
  let subtitle: String
  /// The agent's last message.
  let body: String

  var id: String { session }
}

/// `POST /v1/rex/sessions/<id>/open`: the Mac will switch the phone's Rex app to the session once
/// it connects.
nonisolated struct RexOpenResult: Decodable, Equatable, Sendable {
  let queued: Bool
}
