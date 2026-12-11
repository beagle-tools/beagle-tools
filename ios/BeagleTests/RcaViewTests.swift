import BeagleAPI
import Foundation
import Testing

@testable import Beagle

/// The words an RCA's header and links show, and how its screen tells a 404 apart.
struct RcaViewTests {
  @Test func linksAreLabelledLikeTheTui() {
    #expect(RcaFacts.linkLabel("https://github.com/acme/widgets/pull/42") == "acme/widgets#42")
    #expect(RcaFacts.linkLabel("https://github.com/acme/widgets/issues/40") == "acme/widgets#40")
    #expect(RcaFacts.linkLabel("https://tracker.example.com/ABC-123") == "ABC-123")
    #expect(RcaFacts.linkLabel("https://tracker.example.com") == "tracker.example.com")
    #expect(RcaFacts.linkLabel("not a link") == "not a link")
  }

  @Test func timesListOnlyWhatTheRcaHas() throws {
    let detail = try BeagleAPI.decoder.decode(RcaDetail.self, from: Fixture.data("rca"))
    #expect(RcaFacts.times(detail.rca).map(\.label) == ["opened", "updated", "published"])
    let sparse = try BeagleAPI.decoder.decode(RcaDetail.self, from: Fixture.data("rca-sparse"))
    #expect(RcaFacts.times(sparse.rca).map(\.label) == ["opened"])
  }

  @Test func onlyA404IsMissing() {
    #expect(RcaView.isMissing(APIError.server(status: 404, code: "not_found", message: "x")))
    #expect(!RcaView.isMissing(APIError.server(status: 500, code: nil, message: "x")))
    #expect(!RcaView.isMissing(URLError(.timedOut)))
  }
}
