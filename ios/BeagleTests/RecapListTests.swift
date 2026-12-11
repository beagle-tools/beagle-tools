import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The Recap list screen's pure parts: sections and the state words.
struct RecapListTests {
  let stub = StubServer()

  private func row(_ number: Int, _ state: RecapState) -> RecapRow {
    RecapRow(
      id: "widgets-\(number)", repo: "acme/widgets", number: number, title: "t", state: state,
      ticket: nil, created: nil, url: "https://github.com/acme/widgets/pull/\(number)")
  }

  @Test func theListGroupsRecapsByState() async throws {
    stub.serve(["/v1/recap": Fixture.data("recap-list")])
    let list = try await stub.api().recaps()
    let sections = RecapListView.sections(list.recaps)

    #expect(sections.map(\.state) == [.draft, .open, .merged, .closed])
    #expect(sections[1].rows.map(\.id) == ["widgets-42"])
    #expect(RecapListView.sections([]).isEmpty)
  }

  @Test func sectionsFollowTheTUIsOrderNotTheServers() {
    let rows = [row(1, .merged), row(2, .unknown), row(3, .draft), row(4, .merged)]
    let sections = RecapListView.sections(rows)
    #expect(sections.map(\.state) == [.draft, .merged, .unknown])
    #expect(sections[1].rows.map(\.number) == [1, 4])
  }

  @Test func everyStateHasWords() {
    #expect(RecapState.allCases.allSatisfy { !$0.title.isEmpty && !$0.label.isEmpty })
    #expect(RecapState.draft.title == "Drafts")
    #expect(RecapState.merged.label == "MERGED")
    #expect(RecapState.unknown.title == "Other")
  }
}
