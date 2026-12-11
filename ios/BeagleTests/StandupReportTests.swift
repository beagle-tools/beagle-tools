import BeagleAPI
import Foundation
import Testing

@testable import Beagle

/// The standup screens' pure parts: the header's words, the state counts, PR labels, the 404 state.
struct StandupReportTests {
  private func report() throws -> StandupReport {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(StandupReport.self, from: Fixture.data("standup-latest"))
  }

  @Test func headerWords() throws {
    let report = try report()
    #expect(StandupFacts.day(report) == "Friday · 2026-11-20")
    #expect(StandupFacts.since(report.since) == "since 2026-11-19")
    #expect(StandupFacts.since(nil) == nil)
    #expect(StandupFacts.tickets(1) == "1 ticket")
    #expect(StandupFacts.tickets(6) == "6 tickets")
  }

  @Test func countsFollowTheTicketsOrderAndGroupByState() throws {
    let tickets = try report().tickets
    let counts = StandupFacts.counts(tickets + [tickets[1]])
    #expect(
      counts.map(\.label) == ["In Progress", "In Review", "Blocked", "Done", "Todo", "Parked"])
    #expect(counts.map(\.count) == [1, 2, 1, 1, 1, 1])
    #expect(counts.map(\.kind) == [.progress, .review, .blocked, .done, .todo, .other])
  }

  @Test func aTicketWithNoStateIsLabelledByItsBucket() throws {
    let json = #"""
      {"id":"ABC-1","title":"t","url":null,"state":null,"state_kind":"blocked","systems":[],
      "prs":[],"summary":"","diagrams":[]}
      """#
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    let ticket = try decoder.decode(StandupTicket.self, from: Data(json.utf8))
    #expect(ticket.stateLabel == "blocked")
    #expect(StandupStateKind.allCases.map(\.word).count == 6)
  }

  @Test func prLabels() {
    #expect(StandupFacts.prLabel("https://github.com/acme/widgets/pull/42") == "acme/widgets#42")
    #expect(
      StandupFacts.prLabel("https://git.example.com/acme/widgets/pull/42")
        == "https://git.example.com/acme/widgets/pull/42")
    #expect(
      StandupFacts.prLabel("https://github.com/acme/widgets") == "https://github.com/acme/widgets")
  }

  @Test func onlyA404MeansNoSuchReport() {
    #expect(
      StandupReportView.isMissing(APIError.server(status: 404, code: "not_found", message: "")))
    #expect(
      !StandupReportView.isMissing(APIError.server(status: 500, code: "internal", message: "")))
    #expect(!StandupReportView.isMissing(URLError(.timedOut)))
  }
}

/// The reports list's pure parts.
struct StandupListTests {
  @Test func weekdayFromTheDate() {
    #expect(StandupRowView.weekday("2026-11-20") == "Friday")
    #expect(StandupRowView.weekday("2026-11-19") == "Thursday")
    #expect(StandupRowView.weekday("2026-02-30") == nil)
    #expect(StandupRowView.weekday("latest") == nil)
  }
}
