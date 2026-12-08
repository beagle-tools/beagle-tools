import BeagleAPI
import Foundation

/// The rex endpoints of `beagle serve` (docs/serve-api.md, "Rex").
extension BeagleAPI {
  /// The sessions whose agent is done or needs you, newest first.
  nonisolated func rexSessions() async throws -> RexSessionList {
    try await get(["v1", "rex", "sessions"])
  }

  /// Asks the Mac to switch the phone's Rex app to `session` when it next connects.
  @discardableResult
  nonisolated func openRexSession(_ session: String) async throws -> RexOpenResult {
    try await send("POST", ["v1", "rex", "sessions", session, "open"])
  }
}
