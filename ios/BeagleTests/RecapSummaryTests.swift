import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The recap screen's pure parts: the header's words and the missing-recap check.
struct RecapSummaryTests {
  let stub = StubServer()

  @Test func theHeaderNamesBranchesSizeAndTimes() async throws {
    stub.serve(["/v1/recap/widgets-42": Fixture.data("recap")])
    let m = try await stub.api().recap(id: "widgets-42").manifest

    #expect(RecapFacts.branches(m) == "retry-webhooks → main")
    #expect(RecapFacts.size(m) == "+120 −14 · 6 files")
    #expect(RecapFacts.times(m).map(\.label) == ["opened", "updated"])
  }

  @Test func aDraftWithoutBranchesShowsWhatItHas() async throws {
    stub.serve(["/v1/recap/widgets-44": Fixture.data("recap-draft")])
    let m = try await stub.api().recap(id: "widgets-44").manifest

    #expect(RecapFacts.branches(m) == nil)
    #expect(RecapFacts.size(m) == "+40 −2 · 3 files")
    #expect(RecapFacts.times(m).map(\.timestamp) == ["2026-11-20T10:00:00Z"])
  }

  @Test func onlyA404MeansNoSuchRecap() {
    #expect(RecapView.isMissing(APIError.server(status: 404, code: "not_found", message: "")))
    #expect(!RecapView.isMissing(APIError.server(status: 500, code: nil, message: "")))
    #expect(!RecapView.isMissing(APIError.unauthorized))
    #expect(!RecapView.isMissing(CancellationError()))
  }

  @Test func theTabsAreTheTUIs() {
    #expect(RecapView.Tab.allCases.map(\.rawValue) == ["Summary", "Diff", "Comments"])
  }
}
