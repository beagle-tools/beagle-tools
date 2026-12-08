#if DEBUG
  import Foundation

  /// The demo server's `/v1/agent` routes (docs/serve-api.md, Agent): two projects, a five-step
  /// `ticket` workflow with one run live on `implement` and yesterday's run that failed there, and
  /// two scheduled jobs.
  ///
  /// It ignores query strings: the screens filter what they show. Launch with
  /// `-demo-agentd-stopped` as well to get the daemon-down banner.
  nonisolated enum DemoAgent {
    /// One demo run; times are minutes before now, `ranFor` nil while it is live.
    struct Run {
      let id: String
      let project: String
      let agent: String
      let state: String
      let parent: String?
      let createdAgo: Double
      let ranFor: Double?
      var cost: Double?
      var turns: Int?
      var exit: Int?
      var trigger = "manual"
    }

    static let runs: [Run] = [
      Run(
        id: "implement-20261208190703-a1b2a1b2", project: "acme", agent: "implement",
        state: "running", parent: "context-20261208190650-c3d4c3d4", createdAgo: 9, ranFor: nil),
      Run(
        id: "investigate-20261208190704-b2c3b2c3", project: "acme", agent: "investigate",
        state: "succeeded", parent: "context-20261208190650-c3d4c3d4", createdAgo: 9,
        ranFor: 4.2, cost: 0.22, turns: 14, exit: 0),
      Run(
        id: "context-20261208190650-c3d4c3d4", project: "acme", agent: "context",
        state: "succeeded", parent: "ticket-20261208190640-e5f6e5f6", createdAgo: 11.4,
        ranFor: 2.3, cost: 0.31, turns: 18, exit: 0),
      Run(
        id: "ticket-20261208190640-e5f6e5f6", project: "acme", agent: "ticket",
        state: "succeeded", parent: nil, createdAgo: 12, ranFor: 0.6, cost: 0.04, turns: 3,
        exit: 0),
      Run(
        id: "link-check-20261208185000-0a0b0a0b", project: "docs", agent: "link-check",
        state: "failed", parent: nil, createdAgo: 20, ranFor: 1.1, exit: 2, trigger: "cron"),
      Run(
        id: "link-check-20261208182000-1a1b1a1b", project: "docs", agent: "link-check",
        state: "succeeded", parent: nil, createdAgo: 50, ranFor: 1, exit: 0, trigger: "cron"),
      Run(
        id: "deps-20261208120000-2c2d2c2d", project: "acme", agent: "deps", state: "succeeded",
        parent: nil, createdAgo: 420, ranFor: 6, cost: 0.12, turns: 9, exit: 0, trigger: "cron"),
      Run(
        id: "report-20261207173000-3e3f3e3f", project: "acme", agent: "report",
        state: "succeeded", parent: "investigate-20261207171500-4a4c4a4c", createdAgo: 1530,
        ranFor: 1.5, cost: 0.06, turns: 4, exit: 0),
      Run(
        id: "implement-20261207171500-5d5e5d5e", project: "acme", agent: "implement",
        state: "failed", parent: "context-20261207171200-6f7a6f7a", createdAgo: 1545,
        ranFor: 5.6, cost: 0.42, turns: 31, exit: 1),
      Run(
        id: "investigate-20261207171500-4a4c4a4c", project: "acme", agent: "investigate",
        state: "succeeded", parent: "context-20261207171200-6f7a6f7a", createdAgo: 1545,
        ranFor: 12, cost: 0.35, turns: 22, exit: 0),
      Run(
        id: "context-20261207171200-6f7a6f7a", project: "acme", agent: "context",
        state: "succeeded", parent: "ticket-20261207171000-7b8c7b8c", createdAgo: 1548,
        ranFor: 2.5, cost: 0.29, turns: 17, exit: 0),
      Run(
        id: "ticket-20261207171000-7b8c7b8c", project: "acme", agent: "ticket",
        state: "succeeded", parent: nil, createdAgo: 1550, ranFor: 0.8, cost: 0.05, turns: 3,
        exit: 0),
    ]

    static var stopped: Bool { ProcessInfo.processInfo.arguments.contains("-demo-agentd-stopped") }

    static var routes: [String: Any] {
      var out: [String: Any] = [
        "/v1/agent": overview,
        "/v1/agent/runs": ["runs": runs.map(json)],
      ]
      for run in runs {
        out["/v1/agent/runs/\(run.id)"] = detail(run)
        out["/v1/agent/runs/\(run.id)/log"] = log(run)
      }
      return out
    }

    static func json(_ run: Run) -> [String: Any] {
      let created = DemoData.stamp(minutesAgo: run.createdAgo)
      let finished = run.ranFor.map { DemoData.stamp(minutesAgo: run.createdAgo - $0) }
      return [
        "id": run.id, "project": run.project, "agent": run.agent, "state": run.state,
        "trigger": run.trigger, "parent_run_id": run.parent ?? NSNull(),
        "model": run.agent == "implement" ? "sonnet" : NSNull(),
        "cost_usd": run.cost ?? NSNull(), "num_turns": run.turns ?? NSNull(),
        "exit_code": run.exit ?? NSNull(), "created_at": created, "started_at": created,
        "finished_at": finished ?? NSNull(),
        "duration_seconds": run.ranFor.map { Int($0 * 60) } ?? NSNull(),
      ]
    }

    static func latest(_ project: String, _ agent: String) -> Any {
      runs.first { $0.project == project && $0.agent == agent }.map(json) ?? NSNull()
    }

    static var overview: [String: Any] {
      [
        "daemon": stopped
          ? [
            "state": "stopped", "running": false, "last_heartbeat": DemoData.stamp(minutesAgo: 125),
            "heartbeat_age_seconds": 7500, "tick_seconds": 5,
            "message": "agentd STOPPED (last seen 2h ago) — nothing scheduled, nothing starts",
          ]
          : [
            "state": "running", "running": true, "last_heartbeat": DemoData.stamp(minutesAgo: 0),
            "heartbeat_age_seconds": 3, "tick_seconds": 5, "message": NSNull(),
          ],
        "jobs": [
          ticketJob, job("docs", "link-check", "*/30 * * * *"), job("acme", "deps", "0 3 * * *"),
        ],
        "agents": agents,
      ]
    }

    static var ticketJob: [String: Any] {
      let tree: [(String, Int)] = [
        ("ticket", 0), ("context", 1), ("implement", 2), ("report", 3), ("investigate", 2),
        ("report", 3),
      ]
      let edges = [
        ("ticket", "context"), ("context", "implement"), ("context", "investigate"),
        ("implement", "report"), ("investigate", "report"),
      ]
      var out = job("acme", "ticket", nil)
      out["running"] = true
      out["active_steps"] = ["implement"]
      out["active_run_ids"] = ["implement-20261208190703-a1b2a1b2"]
      out["steps"] = ["ticket", "context", "implement", "investigate", "report"]
      out["edges"] = edges.map { ["from": $0.0, "to": $0.1] }
      out["tree"] = tree.map { ["agent": $0.0, "depth": $0.1] }
      return out
    }

    static func job(_ project: String, _ entry: String, _ schedule: String?) -> [String: Any] {
      [
        "key": "\(project)/\(entry)", "project": project, "entry": entry,
        "schedule": schedule ?? NSNull(), "enabled": true, "running": false, "active_steps": [],
        "active_run_ids": [], "last_run": latest(project, entry), "steps": [entry], "edges": [],
        "tree": [["agent": entry, "depth": 0]],
      ]
    }

    static var agents: [[String: Any]] {
      let specs: [(String, String, String?, [String])] = [
        ("acme", "context", nil, ["implement", "investigate"]),
        ("acme", "deps", "0 3 * * *", []), ("acme", "implement", nil, ["report"]),
        ("acme", "investigate", nil, ["report"]), ("acme", "report", nil, []),
        ("acme", "ticket", nil, ["context"]), ("docs", "link-check", "*/30 * * * *", []),
      ]
      return specs.map { project, name, schedule, triggers in
        [
          "project": project, "name": name, "runner": name == "link-check" ? "script" : "claude",
          "model": name == "implement" ? "sonnet" : NSNull(), "schedule": schedule ?? NSNull(),
          "timezone": "utc", "enabled": true,
          "entrypoint": ["ticket", "deps", "link-check"].contains(name), "triggers": triggers,
          "timeout_minutes": 30, "max_concurrent": NSNull(),
          "running": name == "implement" ? 1 : 0, "pending": 0,
          "last_run": latest(project, name),
        ]
      }
    }

    /// The chain `run` is in: up to its root, then depth-first, children oldest first.
    static func chain(_ run: Run) -> [[String: Any]] {
      var root = run
      while let parent = root.parent, let up = runs.first(where: { $0.id == parent }) { root = up }
      var out: [[String: Any]] = []
      func walk(_ run: Run, _ depth: Int) {
        var row = json(run)
        row["depth"] = depth
        out.append(row)
        let kids = runs.filter { $0.parent == run.id }.sorted { $0.createdAgo > $1.createdAgo }
        for kid in kids { walk(kid, depth + 1) }
      }
      walk(root, 0)
      return out
    }

    static func detail(_ run: Run) -> [String: Any] {
      var head = json(run)
      head["live"] = run.ranFor == nil
      head["params"] =
        run.project == "acme" && run.trigger == "manual" ? ["ticket": "ABC-123"] : [:]
      head["workdir"] = "/Users/me/src/widgets"
      let chain = chain(run)
      let costs = chain.compactMap { $0["cost_usd"] as? Double }
      return [
        "run": head,
        "headline": headline(run) ?? NSNull(),
        "writeup": writeup(run) ?? NSNull(),
        "children": runs.filter { $0.parent == run.id }.reversed().map(json),
        "chain": [
          "root_run_id": chain.first?["id"] ?? run.id,
          "cost_usd": ["total": costs.reduce(0, +), "partial": costs.count < chain.count],
          "runs": chain,
        ],
        "events": Array(entries(run).suffix(20)),
      ]
    }

    static func headline(_ run: Run) -> String? {
      switch (run.agent, run.state) {
      case ("implement", "failed"): "Tests failed in the retry path"
      case ("link-check", "failed"): "2 broken links in getting-started.md"
      default: nil
      }
    }

    static func writeup(_ run: Run) -> [String: Any]? {
      switch (run.agent, run.state) {
      case ("implement", "failed"):
        [
          "kind": "step", "truncated": false,
          "markdown": """
          # Implement ABC-123

          Added the **retry budget** to `client/retry.rs`, but three tests still fail:

          - `retries_stop_after_budget`
          - `backoff_doubles`
          - `jitter_stays_in_range`

          ## Next

          The budget resets per request instead of per client; move it to `Client`.
          """,
        ]
      case ("investigate", _):
        [
          "kind": "investigation", "truncated": false,
          "markdown": """
          # Why retries pile up

          Each request builds its own `RetryPolicy`, so the budget never runs out.
          Under load that means **5×** the upstream calls.

          1. Share one policy per client
          2. Cap concurrent retries at 10
          """,
        ]
      default: nil
      }
    }

    static func entries(_ run: Run) -> [[String: Any]] {
      let start = run.createdAgo
      func entry(_ offset: Double, _ tag: String, _ body: String, _ source: String? = nil)
        -> [String: Any]
      {
        [
          "ts": DemoData.stamp(minutesAgo: start - offset), "tag": tag,
          "source": source ?? NSNull(), "body": body,
        ]
      }
      if run.agent == "link-check" {
        return [
          entry(0, "info", "checking 42 pages", "crawl"),
          entry(0.5, "ok", "docs/index.md", "crawl"),
          entry(0.9, "error", "getting-started.md → https://example.com/old (404)", "crawl"),
          entry(1.0, "error", "2 broken links", "summary"),
          entry(1.1, "state", "failed (exit 2)"),
        ]
      }
      if run.createdAgo > 240 {
        // Pruned: only how it ended is kept.
        return [
          entry(run.ranFor ?? 0, "result", headline(run) ?? "Done."),
          entry(run.ranFor ?? 0, "state", run.state == "failed" ? "failed (exit 1)" : run.state),
        ]
      }
      var out = [
        entry(0, "init", "claude · sonnet · /Users/me/src/widgets"),
        entry(0.1, "thinking", "The ticket asks for a retry budget. Start from the client."),
        entry(0.3, "tool", "Read: client/retry.rs"),
        entry(0.5, "tool_result", "142 lines"),
        entry(1.2, "tool", "Edit: client/retry.rs"),
        entry(2.0, "tool", "Bash: cargo test -p client"),
        entry(3.1, "tool_result", "test result: ok. 48 passed; 0 failed"),
        entry(3.3, "text", "The budget is in place and the client tests pass."),
      ]
      if run.ranFor != nil {
        out.append(entry(run.ranFor ?? 0, "result", "Done in \(run.turns ?? 0) turns."))
        out.append(entry(run.ranFor ?? 0, "state", run.state))
      }
      return out
    }

    static func log(_ run: Run) -> [String: Any] {
      [
        "run_id": run.id, "state": run.state, "live": run.ranFor == nil,
        "pruned": run.createdAgo > 240, "truncated": false, "entries": entries(run),
      ]
    }
  }
#endif
