import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The standup endpoints (Beagle/Tools/Standup/API/StandupAPI.swift) against fixtures
/// `standup-*.json`, captured from a real `beagle serve` reading a neutral example standup store.
///
/// Transport, auth and errors are tested in BeagleKit.
struct StandupAPITests {
  let stub = StubServer()

  @Test func decodesTheListNewestFirst() async throws {
    stub.route { request in
      #expect(request.httpMethod == "GET")
      #expect(request.url?.path() == "/v1/standup")
      return .init(status: 200, body: Fixture.data("standup-list"))
    }
    let list = try await stub.api().standups()

    #expect(list.reports.map(\.date) == ["2026-11-20", "2026-11-19", "2026-11-18"])
    #expect(list.reports.map(\.tickets) == [7, 0, 1])
    let newest = list.reports[0]
    #expect(newest.title == "Webhook retries land")
    #expect(newest.since == "2026-11-19")
    #expect(newest.id == "2026-11-20")
    #expect(newest.route == StandupRoute(date: "2026-11-20"))
    #expect(list.reports[1].title == nil)
  }

  @Test func asksForTheLatestReport() async throws {
    stub.route { request in
      #expect(request.httpMethod == "GET")
      #expect(request.url?.path() == "/v1/standup/latest")
      return .init(status: 200, body: Fixture.data("standup-latest"))
    }
    let report = try await stub.api().standup(date: StandupRoute.latest.date)
    #expect(report.date == "2026-11-20")
  }

  @Test func decodesAReportWithItsOverviewDiagramsAndTickets() async throws {
    stub.serve(["/v1/standup/2026-11-20": Fixture.data("standup-latest")])
    let report = try await stub.api().standup(date: "2026-11-20")

    #expect(report.weekday == "Friday")
    #expect(report.title == "Webhook retries land")
    #expect(report.since == "2026-11-19")
    #expect(report.created == "2026-11-20T11:00:00-05:00")
    #expect(report.overview.hasPrefix("# Since last standup"))
    #expect(report.diagrams.map(\.id) == ["01-flow"])
    #expect(report.diagrams[0].text.contains("deliver again"))
    // Most active first, one ticket per bucket.
    #expect(
      report.tickets.map(\.stateKind) == [.progress, .review, .blocked, .done, .todo, .other])
    let ids = ["ABC-124", "ABC-123", "ABC-130", "ABC-120", "ABC-131", "ABC-140"]
    #expect(report.tickets.map(\.id) == ids)
    // A ticket.toml the Mac couldn't parse is a warning, not a failure.
    #expect(report.warnings.count == 1)
    #expect(report.warnings[0].contains("ABC-141"))

    let review = try #require(report.ticket("ABC-123"))
    #expect(review.title == "Retry webhook deliveries")
    #expect(review.url == "https://tracker.example.com/ABC-123")
    #expect(review.state == "In Review")
    #expect(review.systems == ["webhooks", "queue"])
    #expect(review.prs.count == 2)
    #expect(review.summary.hasPrefix("## TL;DR"))
    #expect(review.diagrams.map(\.name) == ["01-retry"])

    let other = try #require(report.ticket("ABC-140"))
    #expect(other.url == nil)
    #expect(other.state == "Parked")
    #expect(other.summary.isEmpty)
    #expect(report.ticket("ABC-999") == nil)
  }

  @Test func decodesAReportWithNoHeadlineOrTickets() async throws {
    stub.serve(["/v1/standup/2026-11-19": Fixture.data("standup-empty")])
    let report = try await stub.api().standup(date: "2026-11-19")
    #expect(report.weekday == "Thursday")
    #expect(report.title == nil)
    #expect(report.tickets.isEmpty)
    #expect(report.diagrams.isEmpty)
    #expect(report.warnings.isEmpty)
  }

  @Test func anUnknownStateKindReadsAsOther() async throws {
    let json = #"""
      {"date":"2026-11-21","weekday":"Saturday","title":null,"since":null,"created":null,
      "overview":"","diagrams":[],"tickets":[{"id":"ABC-1","title":"t","url":null,"state":null,
      "state_kind":"parked","systems":[],"prs":[],"summary":"","diagrams":[]}],"warnings":[]}
      """#
    stub.serve(["/v1/standup/2026-11-21": Data(json.utf8)])
    let report = try await stub.api().standup(date: "2026-11-21")
    #expect(report.tickets[0].stateKind == .other)
    #expect(report.created == nil)
  }

  @Test func aMissingReportIsAServer404() async {
    let json = #"{"error":{"code":"not_found","message":"no report for `2026-01-01`"}}"#
    stub.serve(["/v1/standup/2026-01-01": Data(json.utf8)], status: 404)
    let error = await #expect(throws: APIError.self) {
      try await stub.api().standup(date: "2026-01-01")
    }
    guard case .server(status: 404, _, _) = error else {
      Issue.record("unexpected \(String(describing: error))")
      return
    }
  }
}
