import BeagleAPI
import Foundation

/// The rex endpoint of `beagle serve` (docs/serve-api.md, "Rex").
extension BeagleAPI {
  /// The latest events, newest first, only for `session` when given.
  nonisolated func rexEvents(session: String? = nil) async throws -> RexEventList {
    try await get(
      ["v1", "rex", "events"],
      query: session.map { [URLQueryItem(name: "session", value: $0)] } ?? [])
  }
}
