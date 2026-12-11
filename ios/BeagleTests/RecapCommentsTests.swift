import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The Comments tab's pure parts: thread order, the synced line and review-state chips.
struct RecapCommentsTests {
  let stub = StubServer()

  @Test func unreadThreadsComeFirstInTheServersOrder() async throws {
    stub.serve(["/v1/recap/widgets-42/comments": Fixture.data("recap-comments")])
    let comments = try await stub.api().recapComments(id: "widgets-42")

    #expect(
      RecapCommentsView.ordered(comments.threads).map(\.id) == ["t-901", "t-910", "r-77", "c-5"])
    #expect(RecapCommentsView.ordered([]).isEmpty)
  }

  @Test func theSyncedLineSaysWhenOrNever() {
    #expect(RecapCommentsView.synced(nil) == "Never synced")
    #expect(RecapCommentsView.synced("not a time") == "Never synced")
    #expect(RecapCommentsView.synced("2026-11-19T09:05:00Z").hasPrefix("Synced "))
  }

  @Test func reviewStatesReadAsWords() {
    #expect(RecapReviewState.word("APPROVED") == "approved")
    #expect(RecapReviewState.word("CHANGES_REQUESTED") == "changes requested")
    #expect(RecapThreadKind.review.word == "review")
    #expect(RecapThreadKind.unknown.word == "comment")
  }
}
