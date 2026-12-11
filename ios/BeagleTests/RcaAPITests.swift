import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The RCA endpoints (Beagle/Tools/RCA/API/RcaAPI.swift) against fixtures `rca-*.json`, captured
/// from a real `beagle serve` reading a neutral example RCA store.
///
/// Transport, auth and errors are tested in BeagleKit.
struct RcaAPITests {
  let stub = StubServer()

  @Test func decodesTheListActiveFirstWithTheArchiveAndBrokenFolders() async throws {
    stub.route { request in
      #expect(request.httpMethod == "GET")
      #expect(request.url?.path() == "/v1/rca")
      return .init(status: 200, body: Fixture.data("rca-list"))
    }
    let list = try await stub.api().rcas()

    #expect(
      list.active.map(\.id) == [
        "2026-12-01-example-queue-backlog", "2026-11-20-example-login-errors",
        "2026-11-02-example-stale-cache", "2026-05-12-example-checkout-timeouts",
      ])
    #expect(list.active.map(\.severity) == [.critical, .medium, .low, .high])
    #expect(list.active.map(\.status) == [.investigating, .review, .agent, .finished])
    #expect(list.archived.map(\.id) == ["2026-10-01-example-dns-blip"])
    #expect(list.archived[0].severity == .info)
    #expect(
      list.broken == [RcaBroken(dir: "half-written", reason: "rca.toml: missing field `title`")])
    #expect(list.warnings.isEmpty)

    let queue = list.rcas[0]
    #expect(queue.title == "Job queue backlog after a worker deploy")
    #expect(queue.systems == ["worker", "job-queue"])
    #expect(queue.tags == ["queue"])
    #expect(queue.updated == nil)
    #expect(queue.prs.isEmpty)
    #expect(!queue.published && queue.publishedAt == nil)
    #expect(queue.route == RcaRoute(id: "2026-12-01-example-queue-backlog"))
    #expect(Timestamp.date(queue.created) != nil)

    let login = list.rcas[1]
    #expect(login.prs.count == 2)
    let checkout = list.rcas[3]
    #expect(checkout.published)
    #expect(checkout.publishedAt != nil)
    #expect(checkout.status.isClosed && !login.status.isClosed)
  }

  @Test func unknownWordsDoNotFailTheList() async throws {
    let json = #"""
      {"rcas":[{"id":"2026-12-09-x","title":"t","severity":"catastrophic","status":"paused",
      "created":"2026-12-09T10:00:00Z","updated":null,"systems":[],"tags":[],"prs":[],
      "published":false,"published_at":null,"archived":false}],"broken":[],
      "warnings":["2026-12-08-y: diagrams/ unreadable"]}
      """#
    stub.serve(["/v1/rca": Data(json.utf8)])
    let list = try await stub.api().rcas()
    #expect(list.rcas[0].severity == .unknown)
    #expect(list.rcas[0].status == .unknown)
    #expect(list.warnings == ["2026-12-08-y: diagrams/ unreadable"])
  }

  @Test func decodesOneRcaWithEverySectionTicketsAndADiagram() async throws {
    stub.serve(["/v1/rca/2026-05-12-example-checkout-timeouts": Fixture.data("rca")])
    let detail = try await stub.api().rca(id: "2026-05-12-example-checkout-timeouts")

    #expect(detail.rca.title == "Checkout timeouts during a config rollout")
    #expect(detail.rca.severity == .high)
    #expect(detail.rca.status == .finished)
    #expect(detail.rca.prs == ["https://github.com/acme/widgets/pull/42"])
    #expect(detail.tickets == ["https://github.com/acme/widgets/issues/40"])
    #expect(
      detail.sections.map(\.name) == [
        "summary", "timeline", "root-cause", "impact", "remediation", "commands", "final-review",
        "notes", "log",
      ])
    #expect(detail.sections[4].title == "Fix")
    #expect(detail.written.count == 9)
    #expect(detail.diagrams == ["01-request-path.txt"])
  }

  @Test func decodesASparseRcaWithMissingSections() async throws {
    stub.serve(["/v1/rca/2026-12-01-example-queue-backlog": Fixture.data("rca-sparse")])
    let detail = try await stub.api().rca(id: "2026-12-01-example-queue-backlog")

    #expect(detail.written.map(\.name) == ["summary", "log"])
    #expect(detail.sections.count == 9)
    #expect(detail.diagrams.isEmpty)
    #expect(detail.rca.status == .investigating)
  }

  @Test func decodesASection() async throws {
    stub.route { request in
      #expect(
        request.url?.path()
          == "/v1/rca/2026-05-12-example-checkout-timeouts/sections/root-cause")
      return .init(status: 200, body: Fixture.data("rca-section"))
    }
    let section = try await stub.api().rcaSection(
      id: "2026-05-12-example-checkout-timeouts", name: "root-cause")
    #expect(section.id == "2026-05-12-example-checkout-timeouts")
    #expect(section.name == "root-cause")
    #expect(section.title == "Root Cause")
    #expect(section.markdown.hasPrefix("# What happened"))
  }

  @Test func aSectionNotWrittenYetIsA404() async throws {
    stub.serve(
      [
        "/v1/rca/2026-12-01-example-queue-backlog/sections/impact": Fixture.data(
          "rca-section-missing")
      ],
      status: 404)
    await #expect {
      try await stub.api().rcaSection(id: "2026-12-01-example-queue-backlog", name: "impact")
    } throws: { error in
      guard case .server(status: 404, let code, _) = error as? APIError else { return false }
      return code == "not_found"
    }
  }

  @Test func decodesADiagramByIndexWithoutColourCodes() async throws {
    stub.route { request in
      #expect(request.url?.path() == "/v1/rca/2026-05-12-example-checkout-timeouts/diagrams/1")
      return .init(status: 200, body: Fixture.data("rca-diagram"))
    }
    let diagram = try await stub.api().rcaDiagram(id: "2026-05-12-example-checkout-timeouts", n: 1)
    #expect(diagram.name == "01-request-path.txt")
    #expect(diagram.text.contains("[pool: too small] BUG"))
    #expect(!diagram.text.contains("\u{1b}"))
    // Wide enough that it must scroll sideways, never wrap.
    #expect((diagram.text.split(separator: "\n").map(\.count).max() ?? 0) > 100)
  }

  @Test func aRouteNamesItsPath() {
    #expect(RcaRoute(id: "2026-05-12-x").segments == ["v1", "rca", "2026-05-12-x"])
  }
}
