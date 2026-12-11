import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The recap endpoints (Beagle/Tools/Recap/API/RecapAPI.swift) against fixtures `recap-*.json`,
/// captured from a real `beagle serve` reading a neutral example recap store.
///
/// Transport, auth and errors are tested in BeagleKit.
struct RecapAPITests {
  let stub = StubServer()

  @Test func decodesTheListAndAsksForTheActiveShelf() async throws {
    stub.route { request in
      #expect(request.httpMethod == "GET")
      #expect(request.url?.path() == "/v1/recap")
      #expect(request.url?.query() == "archived=false")
      return .init(status: 200, body: Fixture.data("recap-list"))
    }
    let list = try await stub.api().recaps()

    #expect(list.recaps.map(\.id) == ["widgets-44", "widgets-42", "docs-site-7", "widgets-38"])
    #expect(list.recaps.map(\.state) == [.draft, .open, .merged, .closed])
    #expect(list.warnings.isEmpty)
    let open = list.recaps[1]
    #expect(open.label == "acme/widgets#42")
    #expect(open.title == "ABC-123: retry webhook deliveries")
    #expect(open.ticket == "ABC-123")
    #expect(open.url == "https://github.com/acme/widgets/pull/42")
    #expect(open.route == RecapRoute(id: "widgets-42"))
    #expect(Timestamp.date(open.created) != nil)
    #expect(list.recaps[2].ticket == nil)
  }

  @Test func asksForTheArchive() async throws {
    stub.route { request in
      #expect(request.url?.query() == "archived=true")
      return .init(status: 200, body: Fixture.data("recap-list-archived"))
    }
    let list = try await stub.api().recaps(archived: true)
    #expect(list.recaps.map(\.id) == ["widgets-30"])
    #expect(list.recaps[0].state == .merged)
  }

  @Test func anUnknownStateDoesNotFailTheList() async throws {
    let json = #"""
      {"recaps":[{"id":"widgets-9","repo":"acme/widgets","number":9,"title":"t",
      "state":"queued","ticket":null,"created":null,"url":"https://github.com/acme/widgets/pull/9"}],
      "warnings":["widgets-8: no recap.toml"]}
      """#
    stub.serve(["/v1/recap": Data(json.utf8)])
    let list = try await stub.api().recaps()
    #expect(list.recaps[0].state == .unknown)
    #expect(list.recaps[0].created == nil)
    #expect(list.warnings == ["widgets-8: no recap.toml"])
  }

  @Test func decodesOneRecapWithItsWriteUpAndDiagrams() async throws {
    stub.serve(["/v1/recap/widgets-42": Fixture.data("recap")])
    let recap = try await stub.api().recap(id: "widgets-42")

    #expect(recap.id == "widgets-42")
    #expect(!recap.archived)
    let m = recap.manifest
    #expect(m.label == "acme/widgets#42")
    #expect(m.state == .open)
    #expect(m.author == "octocat")
    #expect(m.branch == "retry-webhooks")
    #expect(m.base == "main")
    #expect(m.ticket == "ABC-123")
    #expect(m.ticketUrl == "https://tracker.example.com/ABC-123")
    #expect((m.additions, m.deletions, m.files) == (120, 14, 6))
    #expect(m.updated == "2026-11-19T09:02:00Z")
    #expect(m.mergedAt == nil)
    #expect(recap.summary.hasPrefix("## TL;DR"))
    #expect(recap.diagrams.map(\.id) == ["01-retry-loop", "02-colour"])
    #expect(recap.diagrams[0].text.contains("deliver again"))
    // `text` has the colour codes stripped.
    #expect(recap.diagrams[1].text == "ok ──▶ done\n")
    #expect(recap.warnings.isEmpty)
  }

  @Test func decodesARecapWithNullFactsAndNoWriteUp() async throws {
    stub.serve(["/v1/recap/widgets-44": Fixture.data("recap-draft")])
    let recap = try await stub.api().recap(id: "widgets-44")

    #expect(recap.manifest.state == .draft)
    #expect(recap.manifest.branch == nil)
    #expect(recap.manifest.base == nil)
    #expect(recap.manifest.ticketUrl == nil)
    #expect(recap.manifest.updated == nil)
    #expect(recap.summary.isEmpty)
    #expect(recap.diagrams.isEmpty)
  }

  @Test func decodesTheDiff() async throws {
    stub.serve(["/v1/recap/widgets-42/diff": Fixture.data("recap-diff")])
    let diff = try await stub.api().recapDiff(id: "widgets-42")
    #expect(diff.id == "widgets-42")
    #expect(diff.diff.hasPrefix("diff --git a/src/hooks.rs b/src/hooks.rs\n"))
    #expect(!diff.truncated)
  }

  @Test func decodesATruncatedDiff() async throws {
    let json = #"{"id":"widgets-42","diff":"diff --git a/big.txt b/big.txt\n+","truncated":true}"#
    stub.serve(["/v1/recap/widgets-42/diff": Data(json.utf8)])
    #expect(try await stub.api().recapDiff(id: "widgets-42").truncated)
  }

  @Test func decodesThreadsWithAndWithoutAReview() async throws {
    stub.serve(["/v1/recap/widgets-42/comments": Fixture.data("recap-comments")])
    let comments = try await stub.api().recapComments(id: "widgets-42")

    #expect(comments.fetched == "2026-11-19T09:05:00Z")
    #expect(comments.threads.map(\.id) == ["t-901", "t-910", "c-5", "r-77"])
    #expect(comments.threads.map(\.kind) == [.inline, .inline, .conversation, .review])

    let inline = comments.threads[0]
    #expect(inline.path == "src/hooks.rs")
    #expect(inline.line == 88)
    #expect(inline.place == "src/hooks.rs:88")
    #expect(!inline.read && !inline.resolved && !inline.outdated)
    #expect(inline.comments.map(\.author) == ["hubot", "octocat"])
    #expect(inline.comments[0].url.hasSuffix("#discussion_r901"))
    #expect(inline.review?.inShort == "Yes: the reply already adds a backoff.")
    #expect(inline.review?.markdown.hasPrefix("## Detail") == true)
    #expect(inline.review?.current == false)

    let gone = comments.threads[1]
    #expect(gone.line == nil)
    #expect(gone.resolved && gone.outdated)
    #expect(gone.review?.current == true)

    let conversation = comments.threads[2]
    #expect(conversation.path == nil)
    #expect(conversation.read)
    #expect(conversation.review == nil)
    #expect(conversation.comments[0].bot && conversation.comments[0].context)

    let review = comments.threads[3]
    #expect(review.state == "APPROVED")
    #expect(review.place == "review · approved")
  }

  @Test func decodesNeverSyncedCommentsAndUnknownKinds() async throws {
    let json = #"""
      {"id":"widgets-44","fetched":null,"threads":[{"id":"x-1","kind":"discussion","path":null,
      "line":null,"resolved":false,"outdated":false,"state":null,"place":"discussion","read":true,
      "comments":[],"review":null}]}
      """#
    stub.serve(["/v1/recap/widgets-44/comments": Data(json.utf8)])
    let comments = try await stub.api().recapComments(id: "widgets-44")
    #expect(comments.fetched == nil)
    #expect(comments.threads[0].kind == .unknown)
  }

  @Test func aRouteNamesItsPath() {
    #expect(RecapRoute(id: "widgets-42").segments == ["v1", "recap", "widgets-42"])
  }
}
