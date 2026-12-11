import BeagleAPI
import Foundation

/// The RCA endpoints of `beagle serve` (docs/serve-api.md, "RCA"). Read-only: every status
/// change, write-up and archive move stays on the Mac.
extension BeagleAPI {
  /// Every RCA, active and archived, in the TUI sidebar's order, plus any folders that failed to
  /// load.
  nonisolated func rcas() async throws -> RcaList {
    try await get(["v1", "rca"])
  }

  /// One RCA's manifest entry, tickets, which sections exist and its diagram names; an unknown id
  /// answers `404`.
  nonisolated func rca(id: String) async throws -> RcaDetail {
    try await get(RcaRoute(id: id).segments)
  }

  /// One section's Markdown, by its file stem (`root-cause`); `404` while it isn't written yet.
  nonisolated func rcaSection(id: String, name: String) async throws -> RcaSection {
    try await get(RcaRoute(id: id).segments + ["sections", name])
  }

  /// One diagram, by its 1-based index in `RcaDetail.diagrams`.
  nonisolated func rcaDiagram(id: String, n: Int) async throws -> RcaDiagram {
    try await get(RcaRoute(id: id).segments + ["diagrams", String(n)])
  }
}
