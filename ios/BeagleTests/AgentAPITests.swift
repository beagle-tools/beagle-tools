import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The agent endpoints (Beagle/Tools/Agent/API/AgentAPI.swift) against the shapes docs/serve-api.md
/// gives in "Agent".
///
/// Transport, auth and errors are tested in BeagleKit.
struct AgentAPITests {
  let stub = StubServer()

  static func run(
    _ id: String, _ agent: String, _ state: String, parent: String? = nil, depth: Int? = nil,
    created: String = "2026-12-08T19:07:03Z", cost: String = "null"
  ) -> String {
    """
    {"id":"\(id)","project":"acme","agent":"\(agent)","state":"\(state)","trigger":"manual",
     "parent_run_id":\(parent.map { "\"\($0)\"" } ?? "null"),"model":null,"cost_usd":\(cost),
     "num_turns":null,"exit_code":null,"created_at":"\(created)","started_at":"\(created)",
     "finished_at":null,"duration_seconds":null\(depth.map { ",\"depth\":\($0)" } ?? "")}
    """
  }

  static let overview = Data(
    """
    {"daemon":{"state":"stopped","running":false,"last_heartbeat":null,
      "heartbeat_age_seconds":null,"tick_seconds":null,
      "message":"agentd STOPPED (last seen 2h ago) — nothing scheduled, nothing starts"},
     "jobs":[{"key":"acme/ticket","project":"acme","entry":"ticket","schedule":null,
      "enabled":true,"running":true,"active_steps":["implement"],
      "active_run_ids":["implement-1"],"last_run":\(run("ticket-1", "ticket", "succeeded")),
      "steps":["ticket","context","implement","investigate","report"],
      "edges":[{"from":"ticket","to":"context"},{"from":"context","to":"implement"},
       {"from":"context","to":"investigate"},{"from":"implement","to":"report"},
       {"from":"investigate","to":"report"}],
      "tree":[{"agent":"ticket","depth":0},{"agent":"context","depth":1},
       {"agent":"implement","depth":2},{"agent":"report","depth":3},
       {"agent":"investigate","depth":2},{"agent":"report","depth":3}]}],
     "agents":[{"project":"acme","name":"implement","runner":"claude","model":"sonnet",
      "schedule":null,"timezone":"utc","enabled":true,"entrypoint":false,"triggers":["report"],
      "timeout_minutes":30,"max_concurrent":null,"running":1,"pending":0,
      "last_run":\(run("implement-1", "implement", "running", parent: "context-1"))},
      {"project":"acme","name":"cleanup","runner":"script","model":null,"schedule":null,
      "timezone":"local","enabled":false,"entrypoint":false,"triggers":[],
      "timeout_minutes":null,"max_concurrent":2,"running":0,"pending":0,"last_run":null}]}
    """.utf8)

  @Test func decodesTheOverview() async throws {
    stub.serve(["/v1/agent": Self.overview])
    let overview = try await stub.api().agentOverview()

    #expect(overview.daemon.state == .stopped)
    #expect(!overview.daemon.running)
    #expect(overview.daemon.message?.hasPrefix("agentd STOPPED") == true)
    let job = try #require(overview.jobs.first)
    #expect(job.key == "acme/ticket" && job.schedule == nil && job.running)
    #expect(job.activeSteps == ["implement"])
    #expect(job.lastRun?.state == .succeeded)
    #expect(job.steps.count == 5)
    #expect(job.edges.contains(JobEdge(from: "investigate", to: "report")))
    #expect(job.tree.map(\.depth) == [0, 1, 2, 3, 2, 3])
    let implement = try #require(overview.agent("acme", "implement"))
    #expect(implement.lastRun?.state == .running)
    #expect(implement.lastRun?.parentRunId == "context-1")
    #expect(implement.running == 1 && implement.timeoutMinutes == 30)
    // In no job's steps.
    #expect(overview.looseAgents.map(\.name) == ["cleanup"])
  }

  @Test func sendsTheRunFilters() async throws {
    stub.route { request in
      #expect(request.url?.path() == "/v1/agent/runs")
      let query = request.url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false) }
      #expect(
        query?.queryItems == [
          URLQueryItem(name: "project", value: "acme"),
          URLQueryItem(name: "state", value: "timedout"),
          URLQueryItem(name: "limit", value: "20"),
        ])
      let body = "{\"runs\":[\(Self.run("ticket-1", "ticket", "timedout"))]}"
      return .init(status: 200, body: Data(body.utf8))
    }
    let list = try await stub.api().agentRuns(project: "acme", state: .timedout, limit: 20)
    #expect(list.runs.map(\.state) == [.timedout])
  }

  @Test func decodesARunWithItsChain() async throws {
    let detail = """
      {"run":{"id":"implement-1","project":"acme","agent":"implement","state":"failed",
        "trigger":"manual","parent_run_id":"context-1","model":"sonnet","cost_usd":0.42,
        "num_turns":31,"exit_code":1,"created_at":"2026-12-08T19:07:03Z",
        "started_at":"2026-12-08T19:07:05Z","finished_at":"2026-12-08T19:12:40Z",
        "duration_seconds":335,"live":false,"params":{"ticket":"ABC-123","retries":3},
        "workdir":"/Users/me/src/widgets"},
       "headline":"Tests failed in the retry path",
       "writeup":{"kind":"step","markdown":"# Implement","truncated":false},
       "children":[\(Self.run("report-1", "report", "pending", parent: "implement-1"))],
       "chain":{"root_run_id":"ticket-1","cost_usd":{"total":1.37,"partial":true},
        "runs":[\(Self.run("ticket-1", "ticket", "succeeded", depth: 0)),
         \(Self.run("implement-1", "implement", "failed", parent: "ticket-1", depth: 1))]},
       "events":[{"ts":"2026-12-08T19:12:39Z","tag":"error","source":"test","body":"3 failed"}]}
      """
    stub.serve(["/v1/agent/runs/implement-1": Data(detail.utf8)])
    let run = try await stub.api().agentRun("implement-1")

    #expect(run.run.state == .failed && run.run.exitCode == 1 && run.run.live == false)
    #expect(run.run.costUsd == 0.42 && run.run.numTurns == 31 && run.run.durationSeconds == 335)
    #expect(run.run.params?["ticket"]?.text == "ABC-123")
    #expect(run.run.params?["retries"]?.text == "3")
    #expect(run.headline == "Tests failed in the retry path")
    #expect(run.writeup?.kind == "step")
    #expect(run.children.map(\.state) == [.pending])
    #expect(run.chain.costUsd == RunChain.Cost(total: 1.37, partial: true))
    #expect(run.chain.runs.map(\.depth) == [0, 1])
    #expect(run.events.first?.source == "test")
  }

  @Test func decodesAPrunedLogAndSendsLines() async throws {
    stub.route { request in
      #expect(request.url?.path() == "/v1/agent/runs/implement-1/log")
      #expect(request.url?.query() == "lines=50")
      let body = """
        {"run_id":"implement-1","state":"failed","live":false,"pruned":true,"truncated":false,
         "entries":[{"ts":"2026-12-08T19:12:39Z","tag":"state","source":null,"body":"failed"},
          {"ts":"2026-12-08T19:12:40Z","tag":"something-new","source":null,"body":"x"}]}
        """
      return .init(status: 200, body: Data(body.utf8))
    }
    let log = try await stub.api().agentRunLog("implement-1", lines: 50)
    #expect(log.pruned && !log.live && log.state == .failed)
    #expect(log.entries.map(\.tag) == ["state", "something-new"])
  }

  @Test func unknownStatesDecodeAsUnknown() throws {
    let json = Data(#"["timedout", "paused"]"#.utf8)
    #expect(try JSONDecoder().decode([RunState].self, from: json) == [.timedout, .unknown])
  }
}
