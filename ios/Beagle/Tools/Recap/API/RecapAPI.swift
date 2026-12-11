import BeagleAPI
import Foundation

/// The recap endpoints of `beagle serve` (docs/serve-api.md, "Recap"). Read-only: syncing,
/// archiving and writing reviews stay on the Mac, and the server never calls GitHub.
extension BeagleAPI {
  /// The rows `beagle recap list --json` prints (drafts, open, merged, closed), or the archive's.
  nonisolated func recaps(archived: Bool = false) async throws -> RecapList {
    try await get(
      ["v1", "recap"], query: [URLQueryItem(name: "archived", value: archived ? "true" : "false")])
  }

  /// One recap's manifest, Markdown write-up and diagrams; an unknown id answers `404`.
  nonisolated func recap(id: String) async throws -> RecapDetail {
    try await get(RecapRoute(id: id).segments)
  }

  /// One recap's unified diff, cut at 2 MB (`truncated`).
  nonisolated func recapDiff(id: String) async throws -> RecapDiff {
    try await get(RecapRoute(id: id).segments + ["diff"])
  }

  /// One recap's comment threads as last synced, each with its read state and agent review.
  nonisolated func recapComments(id: String) async throws -> RecapComments {
    try await get(RecapRoute(id: id).segments + ["comments"])
  }
}
