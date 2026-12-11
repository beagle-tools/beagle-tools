import BeagleAPI
import Foundation
import Testing

@testable import Beagle

/// How the agent screens shape a job and its runs (Beagle/Tools/Agent/Workflow.swift).
struct AgentWorkflowTests {
  static func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try BeagleAPI.decoder.decode(T.self, from: Data(json.utf8))
  }

  @Test func treeLinesDrawBranchesAndRails() {
    // ticket > context > (implement > report), (investigate > report)
    #expect(
      TreeLines.prefixes([0, 1, 2, 3, 2, 3]) == [
        "", "└─ ", "   ├─ ", "   │  └─ ", "   └─ ", "      └─ ",
      ])
    #expect(TreeLines.prefixes([0, 0]) == ["", ""])
    #expect(TreeLines.prefixes([]).isEmpty)
  }

  @Test func aJobsStepsCarryTheirLatestStateAndWhatIsRunning() async throws {
    let overview = try Self.decode(
      AgentOverview.self, String(decoding: AgentAPITests.overview, as: UTF8.self))
    let job = try #require(overview.jobs.first)
    let steps = job.workflow(in: overview)

    #expect(
      steps.map(\.agent) == ["ticket", "context", "implement", "report", "investigate", "report"])
    #expect(steps.map(\.running) == [false, false, true, false, false, false])
    #expect(steps[2].lastRun?.state == .running)
    // No agent spec for these in the fixture: never run.
    #expect(steps[1].lastRun == nil)
    // A step reachable two ways is drawn twice, the second time marked repeated.
    #expect(steps.map(\.repeated) == [false, false, false, false, false, true])
  }

  @Test func runsGroupIntoWorkflowRunsNewestFirst() throws {
    let runs = try Self.decode(
      [AgentRun].self,
      """
      [\(AgentAPITests.run("impl-2", "implement", "running", parent: "ctx-2", created: "2026-12-08T19:09:00Z")),
       \(AgentAPITests.run("inv-2", "investigate", "succeeded", parent: "ctx-2", created: "2026-12-08T19:08:59Z", cost: "0.2")),
       \(AgentAPITests.run("ctx-2", "context", "succeeded", parent: "ticket-2", created: "2026-12-08T19:08:00Z", cost: "0.3")),
       \(AgentAPITests.run("ticket-2", "ticket", "succeeded", created: "2026-12-08T19:07:00Z", cost: "0.1")),
       \(AgentAPITests.run("impl-1", "implement", "failed", parent: "ticket-1", created: "2026-12-07T10:01:00Z", cost: "0.4")),
       \(AgentAPITests.run("ticket-1", "ticket", "succeeded", created: "2026-12-07T10:00:00Z", cost: "0.1"))]
      """)
    let grouped = WorkflowRun.group(runs, entry: "ticket")

    #expect(grouped.map(\.id) == ["ticket-2", "ticket-1"])
    #expect(grouped[0].runs.map(\.id) == ["ticket-2", "ctx-2", "inv-2", "impl-2"])
    #expect(grouped[0].runs.map(\.depth) == [0, 1, 2, 2])
    #expect(grouped[0].state == .running)
    #expect(grouped[0].cost.partial)
    #expect(grouped[1].state == .failed)
    #expect(abs(grouped[1].cost.total - 0.5) < 0.0001 && !grouped[1].cost.partial)
  }

  @Test func formatsDurationsCostsAndSchedules() {
    #expect(AgentFormat.duration(42) == "42s")
    #expect(AgentFormat.duration(335) == "5m 35s")
    #expect(AgentFormat.duration(7_500) == "2h 05m")
    #expect(AgentFormat.cost(1.371) == "$1.37")
    #expect(AgentFormat.cost(0.004) == "$0.004")
    #expect(AgentFormat.schedule(nil) == "on demand")
    #expect(AgentFormat.schedule("0 3 * * *") == "cron 0 3 * * *")
  }

  @Test func aLiveRunCountsFromItsStart() throws {
    let run = try Self.decode(
      AgentRun.self, AgentAPITests.run("x", "implement", "running", created: "2026-12-08T19:00:00Z")
    )
    let now = try #require(Timestamp.date("2026-12-08T19:02:05Z"))
    #expect(run.elapsed(now: now) == 125)
  }

  @Test func watchingRefreshesFastestAndIdleScreensRarely() {
    // The play toggle or a live log: a run that starts shows within two seconds.
    #expect(RefreshPace.interval(live: false, watching: true) == .seconds(2))
    #expect(RefreshPace.interval(live: true, watching: true) == .seconds(2))
    // Something running on screen, nobody watching.
    #expect(RefreshPace.interval(live: true, watching: false) == .seconds(3))
    // Nothing running: rarely, so an open screen costs the Mac almost nothing.
    #expect(RefreshPace.interval(live: false, watching: false) == .seconds(15))
  }
}
