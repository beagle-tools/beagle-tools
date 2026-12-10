import BeagleAPI
import Foundation

/// The tandem endpoints of `beagle serve` (docs/serve-api.md, "Tandem"). Read-only: posting
/// comments and approving stay on the Mac.
extension BeagleAPI {
  /// The review queue, in the order `beagle tandem list` prints it (ready first).
  nonisolated func tandemQueue() async throws -> TandemQueue {
    try await get(["v1", "tandem", "queue"])
  }

  /// One PR's agent summary and local review comments.
  ///
  /// `repo` is `owner/name`; a PR with no review store yet answers `404`.
  nonisolated func tandemPR(repo: String, number: Int) async throws -> TandemPR {
    try await get(TandemPRRoute(repo: repo, number: number).segments)
  }
}
