import BeagleAPI
import Foundation
import Testing

@testable import Beagle

/// The RCA list's groups and the words its rows use.
struct RcaListTests {
  func list() throws -> RcaList {
    try BeagleAPI.decoder.decode(RcaList.self, from: Fixture.data("rca-list"))
  }

  @Test func activeRcasSplitIntoOpenThenFinishedInServerOrder() throws {
    let groups = RcaListView.groups(try list(), archived: false)
    #expect(groups.map(\.title) == ["Open", "Finished"])
    #expect(
      groups[0].rows.map(\.id) == [
        "2026-12-01-example-queue-backlog", "2026-11-20-example-login-errors",
        "2026-11-02-example-stale-cache",
      ])
    #expect(groups[1].rows.map(\.id) == ["2026-05-12-example-checkout-timeouts"])
  }

  @Test func theArchiveIsOneGroup() throws {
    let groups = RcaListView.groups(try list(), archived: true)
    #expect(groups.map(\.title) == ["Archived"])
    #expect(groups[0].rows.map(\.id) == ["2026-10-01-example-dns-blip"])
  }

  @Test func emptyGroupsAreLeftOut() {
    let empty = RcaList(rcas: [], broken: [], warnings: [])
    #expect(RcaListView.groups(empty, archived: false).isEmpty)
    #expect(RcaListView.groups(empty, archived: true).isEmpty)
  }

  @Test func severityAndStatusUseTheTuisWords() {
    #expect(RcaSeverity.allCases.map(\.badge) == ["CRIT", "HIGH", "MED", "LOW", "INFO", "????"])
    #expect(RcaStatus.finalReview.word == "final review")
    #expect(RcaStatus.investigating.word == "investigating")
    #expect(RcaStatus.finished.meaning == "verified and closed")
    #expect(RcaSeverity.unknown.word == "unknown severity")
  }
}
