import BeagleAPI
import Foundation

/// The rex endpoints of `beagle serve` (docs/serve-api.md, "Rex").
extension BeagleAPI {
  /// The sessions whose agent is done or needs you, newest first.
  nonisolated func rexSessions() async throws -> RexSessionList {
    try await get(["v1", "rex", "sessions"])
  }
}
