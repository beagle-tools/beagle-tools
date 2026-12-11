import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The sandbox endpoints (Beagle/Tools/Sandbox/API/SandboxAPI.swift) against fixtures captured
/// from a local `beagle serve` over neutral run folders (`sandbox-*.json`).
///
/// Transport, auth and errors are tested in BeagleKit.
struct SandboxAPITests {
  let stub = StubServer()

  @Test func decodesTheListNewestFirst() async throws {
    stub.serve(["/v1/sandbox": Fixture.data("sandbox-runs")])
    let list = try await stub.api().sandboxRuns()

    #expect(list.runs.map(\.id) == ["add-docs-77c1", "old-lint-0b2e"])
    let blocked = list.runs[0]
    #expect(blocked.title == "Write the API docs")
    #expect(blocked.status == .blocked)
    #expect(!blocked.live)
    #expect(blocked.attempt == 2)
    #expect(SandboxFormat.rounds(blocked) == "4/10")
    #expect(SandboxFormat.spend(blocked) == "$2.10 / $5.00")
    #expect(blocked.runtimeSecs == 2700)
    #expect(blocked.stopReason == "blocked_auth")
    #expect(blocked.detail == "Claude's token was rejected (401) at round 4.")
    #expect(Timestamp.date(blocked.started) != nil)
    #expect(blocked.route == SandboxRunRoute(id: "add-docs-77c1", title: "Write the API docs"))
    #expect(list.runs[1].status == .done)
    #expect(list.runs[1].detail == nil)
  }

  @Test func decodesAnEmptyListAndAnUnknownStatus() async throws {
    stub.serve([
      "/v1/sandbox": Data(#"{"runs":[]}"#.utf8)
    ])
    #expect(try await stub.api().sandboxRuns().runs.isEmpty)
    let raw = Data(#""paused""#.utf8)
    #expect(try JSONDecoder().decode(SandboxStatus.self, from: raw) == .unknown)
  }

  @Test func decodesARunWithItsCheckpointStackAndTraffic() async throws {
    stub.serve(["/v1/sandbox/add-docs-77c1": Fixture.data("sandbox-run")])
    let detail = try await stub.api().sandboxRun("add-docs-77c1")

    #expect(detail.run.status == .blocked)
    #expect(detail.checkpoint?.hasPrefix("+++") == true)
    #expect(detail.checkpointBody?.hasPrefix("## Done") == true)
    #expect(detail.prs.map(\.number) == [101, 102])
    #expect(detail.prs[0].title == "move the client into its own module")
    #expect(detail.prs[1].url == "https://github.com/acme/widgets/pull/102")
    #expect(!detail.prsPlanned)
    #expect(detail.scoutProject == "sandbox-add-docs-77c1")
    #expect(detail.scoutTask == nil)
    #expect(detail.traffic.count == 2)
    #expect(detail.traffic[0].allowed)
    #expect(!detail.traffic[1].allowed)
    #expect(SandboxFormat.target(detail.traffic[1]) == "telemetry.example.com")
    #expect(SandboxFormat.bytes(detail.traffic[0].received) == "883.0 KiB")
  }

  @Test func aRunWithNoOpenedPRsShowsThePlannedStack() async throws {
    stub.serve(["/v1/sandbox/old-lint-0b2e": Fixture.data("sandbox-run-done")])
    let detail = try await stub.api().sandboxRun("old-lint-0b2e")
    #expect(detail.run.status == .done)
    #expect(detail.run.detail == nil)
    #expect(detail.checkpoint == nil)
    #expect(detail.checkpointBody == nil)
    #expect(detail.prsPlanned)
    #expect(detail.prs.map(\.name) == ["01-extract-client", "02-api-docs"])
    #expect(detail.prs.allSatisfy { $0.number == nil && $0.url == nil })
    #expect(detail.traffic.isEmpty)
  }

  @Test func frontmatterIsDroppedOnlyWhenItIsThere() {
    #expect(SandboxRunDetail.withoutFrontmatter("+++\na = 1\n+++\n\n## Done") == "\n## Done")
    #expect(SandboxRunDetail.withoutFrontmatter("## Done\n+++") == "## Done\n+++")
    #expect(SandboxRunDetail.withoutFrontmatter("+++\nno end") == "+++\nno end")
  }

  @Test func stopReasonsReadAsWords() {
    #expect(SandboxFormat.reason("blocked_auth") == "needs a login")
    #expect(SandboxFormat.reason("budget") == "hit its budget")
    #expect(SandboxFormat.reason("something_new") == "something new")
  }
}
