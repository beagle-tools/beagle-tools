import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The tandem endpoints (Beagle/Tools/Tandem/API/TandemAPI.swift) against the shapes
/// docs/serve-api.md gives in "Tandem" (fixtures `tandem-*.json`, copied from its examples).
///
/// Transport, auth and errors are tested in BeagleKit.
struct TandemAPITests {
  let stub = StubServer()

  @Test func decodesTheQueueInTheServersOrder() async throws {
    stub.serve(["/v1/tandem/queue": Fixture.data("tandem-queue")])
    let queue = try await stub.api().tandemQueue()

    #expect(
      queue.prs.map(\.id) == [
        "acme/widgets#42", "acme/widgets#43", "acme/docs-site#7", "acme/widgets#40",
        "acme/widgets#38", "acme/widgets#36",
      ])
    #expect(queue.prs.map(\.stage) == [.ready, .reviewing, .queued, .failed, .merged, .unknown])
    let ready = queue.prs[0]
    #expect(ready.title == "ABC-123: retry webhook deliveries")
    #expect(ready.verdict == .withSuggestions)
    #expect(ready.openComments == 2)
    #expect(ready.route == TandemPRRoute(repo: "acme/widgets", number: 42))
    #expect(Timestamp.date(ready.requestedAt) != nil)
    #expect(queue.prs[1].verdict == nil)
    #expect(queue.prs[2].title == nil)
    #expect(queue.prs[2].startedAt == nil)
    #expect(queue.prs[3].error == "agent exited 1: rate limited")
    #expect(queue.prs[4].approved)
    // A stage or verdict from a newer server doesn't fail the queue.
    #expect(queue.prs[5].verdict == .unknown)
  }

  @Test func decodesAnEmptyQueue() async throws {
    stub.serve(["/v1/tandem/queue": Data(#"{"prs":[]}"#.utf8)])
    #expect(try await stub.api().tandemQueue().prs.isEmpty)
  }

  @Test func decodesAReviewedPRWithItsSummaryAndReplies() async throws {
    stub.serve(["/v1/tandem/prs/acme/widgets/42": Fixture.data("tandem-pr")])
    let pr = try await stub.api().tandemPR(repo: "acme/widgets", number: 42)

    #expect(pr.repo == "acme/widgets")
    #expect(pr.number == 42)
    #expect(pr.url == "https://github.com/acme/widgets/pull/42")
    #expect(pr.state == .open)
    #expect(pr.author == "octocat")
    #expect(pr.verdict == .withSuggestions)
    #expect(pr.summary?.agent == "claude")
    #expect(pr.summary?.headSha == "4be1c0d")
    #expect(pr.summary?.markdown.hasPrefix("**Mergeable with suggestions**") == true)
    #expect(pr.comments.count == 2)

    let issue = pr.comments[0]
    #expect(issue.severity == .issue)
    #expect(issue.status == .open)
    #expect(!issue.posted)
    #expect(issue.tag == "correctness")
    #expect(issue.location == "src/hooks.rs:88")
    #expect(issue.replies.map(\.author) == ["octocat"])
    #expect(issue.replies[0].replies.isEmpty)

    // Unknown severity and status decode instead of failing; a range shows both ends.
    let nit = pr.comments[1]
    #expect(nit.severity == .unknown)
    #expect(nit.status == .unknown)
    #expect(nit.posted)
    #expect(nit.tag == nil)
    #expect(nit.suggestion == "let max_attempts = 5;")
    #expect(nit.location == "src/retry.rs:10-14")
  }

  @Test func decodesAPRBeforeItsReviewAndDetails() async throws {
    stub.serve(["/v1/tandem/prs/acme/docs-site/7": Fixture.data("tandem-pr-pending")])
    let pr = try await stub.api().tandemPR(repo: "acme/docs-site", number: 7)

    #expect(pr.title == nil)
    #expect(pr.url == nil)
    #expect(pr.state == nil)
    #expect(pr.author == nil)
    #expect(pr.verdict == nil)
    #expect(pr.summary == nil)
    #expect(pr.comments.isEmpty)
  }

  @Test func aPRRouteNamesItsPath() {
    let route = TandemPRRoute(repo: "acme/widgets", number: 42)
    #expect(route.label == "acme/widgets#42")
    #expect(route.segments == ["v1", "tandem", "prs", "acme", "widgets", "42"])
  }
}
