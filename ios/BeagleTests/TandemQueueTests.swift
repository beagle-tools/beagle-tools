import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The Tandem queue screen's pure parts: sections and the stage and verdict words.
struct TandemQueueTests {
  let stub = StubServer()

  @Test func theQueueGroupsRowsByStageInTheServersOrder() async throws {
    stub.serve(["/v1/tandem/queue": Fixture.data("tandem-queue")])
    let queue = try await stub.api().tandemQueue()
    let sections = TandemQueueView.sections(queue.prs)

    #expect(sections.map(\.stage) == [.ready, .reviewing, .queued, .failed, .merged, .unknown])
    #expect(sections[0].rows.map(\.number) == [42])
    #expect(sections[3].rows.first?.error == "agent exited 1: rate limited")
    #expect(TandemQueueView.sections([]).isEmpty)
  }

  @Test func mergedAndClosedShareASection() {
    let rows = [TandemStage.merged, .closed, .ready, .merged].enumerated().map { index, stage in
      TandemQueueRow(
        repo: "acme/widgets", number: index, title: nil, stage: stage, verdict: nil,
        openComments: 0, requestedAt: "2026-11-19T08:00:00Z", startedAt: nil, approved: false,
        error: nil)
    }
    let sections = TandemQueueView.sections(rows)
    #expect(sections.map(\.stage) == [.merged, .ready])
    #expect(sections[0].rows.map(\.number) == [0, 1, 3])
    #expect(sections[0].stage.title == "Merged / closed")
  }

  @Test func everyStageAndVerdictHasWords() {
    #expect(TandemStage.allCases.allSatisfy { !$0.title.isEmpty })
    #expect(TandemStage.ready.title == "Ready")
    #expect(TandemVerdict.allCases.allSatisfy { !$0.badge.isEmpty && !$0.label.isEmpty })
    #expect(TandemVerdict.notMergeable.badge == "block")
    #expect(TandemVerdict.withSuggestions.label == "Mergeable with suggestions")
  }
}
