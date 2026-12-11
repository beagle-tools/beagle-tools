import BeagleAPI
import Foundation

/// The sandbox endpoints of `beagle serve` (docs/serve-api.md, "Sandbox"). Read-only: stopping and
/// resuming a run stay on the Mac.
extension BeagleAPI {
  /// Every run, newest start first.
  nonisolated func sandboxRuns() async throws -> SandboxRuns {
    try await get(["v1", "sandbox"])
  }

  /// One run's status, checkpoint, PR stack and recent traffic; an unknown id answers `404`.
  nonisolated func sandboxRun(_ id: String) async throws -> SandboxRunDetail {
    try await get(["v1", "sandbox", id])
  }
}
