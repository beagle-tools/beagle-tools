import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The Tandem PR screen's pure parts: comments grouped by file, chip words, the 404 state.
struct TandemPRTests {
  let stub = StubServer()

  @Test func commentsAreGroupedByFileInTheServersOrder() async throws {
    stub.serve(["/v1/tandem/prs/acme/widgets/42": Fixture.data("tandem-pr")])
    let pr = try await stub.api().tandemPR(repo: "acme/widgets", number: 42)
    let files = TandemPRView.files(pr.comments)

    #expect(files.map(\.path) == ["src/hooks.rs", "src/retry.rs"])
    #expect(files[0].comments.first?.replies.first?.body == "Good catch, capping at 5.")
    #expect(files[1].comments.first?.suggestion == "let max_attempts = 5;")
    #expect(TandemPRView.files([]).isEmpty)
  }

  @Test func rootsOnTheSameFileStayTogether() {
    let comments = ["a.rs", "b.rs", "a.rs"].enumerated().map { index, path in
      TandemComment(
        id: "\(index)", path: path, line: index + 1, endLine: nil, severity: .info,
        status: .open, posted: false, author: "claude", tag: nil, body: "x", suggestion: nil,
        createdAt: "2026-11-19T08:19:00Z", replies: [])
    }
    let files = TandemPRView.files(comments)
    #expect(files.map(\.path) == ["a.rs", "b.rs"])
    #expect(files[0].comments.map(\.id) == ["0", "2"])
  }

  @Test func everySeverityAndStatusHasAWord() {
    #expect(TandemSeverity.allCases.allSatisfy { !$0.word.isEmpty })
    #expect(TandemCommentStatus.allCases.allSatisfy { !$0.word.isEmpty })
    #expect(TandemSeverity.blocker.word == "blocker")
    #expect(TandemSeverity.unknown.word == "other")
    #expect(TandemCommentStatus.unknown.word == "other")
  }

  @Test func onlyA404MeansNoReviewYet() {
    #expect(TandemPRView.isMissing(APIError.server(status: 404, code: "not_found", message: "")))
    #expect(!TandemPRView.isMissing(APIError.server(status: 500, code: nil, message: "")))
    #expect(!TandemPRView.isMissing(APIError.unauthorized))
    #expect(!TandemPRView.isMissing(CancellationError()))
  }
}
