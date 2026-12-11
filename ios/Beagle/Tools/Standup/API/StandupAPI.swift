import BeagleAPI
import Foundation

/// The standup endpoints of `beagle serve` (docs/serve-api.md, "Standup"). Read-only: reports are
/// written on the Mac by `beagle standup` and its agent.
extension BeagleAPI {
  /// The rows `beagle standup list --json` prints, newest first.
  nonisolated func standups() async throws -> StandupList {
    try await get(["v1", "standup"])
  }

  /// One report: its overview, diagrams and tickets, most active first.
  ///
  /// `date` is `YYYY-MM-DD` or `latest`; a date with no report (or `latest` with none at all)
  /// answers `404`.
  nonisolated func standup(date: String) async throws -> StandupReport {
    try await get(StandupRoute(date: date).segments)
  }
}
