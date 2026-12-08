import BeagleAPI
import Foundation

/// The agent endpoints of `beagle serve` (docs/serve-api.md, "Agent").
extension BeagleAPI {
  /// The daemon, every job with its shape, and every agent.
  nonisolated func agentOverview() async throws -> AgentOverview {
    try await get(["v1", "agent"])
  }

  /// Runs newest first; every filter is optional (the server clamps `limit` to 1...500).
  nonisolated func agentRuns(
    project: String? = nil, agent: String? = nil, state: RunState? = nil, limit: Int = 50
  ) async throws -> RunList {
    var query: [URLQueryItem] = []
    if let project { query.append(URLQueryItem(name: "project", value: project)) }
    if let agent { query.append(URLQueryItem(name: "agent", value: agent)) }
    if let state { query.append(URLQueryItem(name: "state", value: state.rawValue)) }
    query.append(URLQueryItem(name: "limit", value: String(limit)))
    return try await get(["v1", "agent", "runs"], query: query)
  }

  /// One run, its chain, write-up and recent events.
  nonisolated func agentRun(_ id: String) async throws -> RunDetail {
    try await get(["v1", "agent", "runs", id])
  }

  /// The last `lines` entries of a run's feed (the server caps it at 500).
  nonisolated func agentRunLog(_ id: String, lines: Int = 200) async throws -> RunLog {
    try await get(
      ["v1", "agent", "runs", id, "log"],
      query: [URLQueryItem(name: "lines", value: String(lines))])
  }
}
