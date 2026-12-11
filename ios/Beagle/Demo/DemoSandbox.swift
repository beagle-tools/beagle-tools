#if DEBUG
  import Foundation

  /// The demo server's sandbox routes (docs/serve-api.md, Sandbox): `GET /v1/sandbox` with a
  /// running run, one blocked on a login (attempt 2, with a checkpoint and two draft PRs) and a
  /// done one, and `GET /v1/sandbox/{id}` for each.
  nonisolated enum DemoSandbox {
    static func run(
      _ id: String, _ title: String, _ status: String, live: Bool = false, attempt: Int = 1,
      round: Int, cost: Double, minutesAgo: Double, runtime: Int, lastEvent: String,
      reason: String? = nil, detail: String? = nil
    ) -> [String: Any] {
      [
        "id": id, "title": title, "status": status, "live": live, "attempt": attempt,
        "round": round, "max_rounds": 10, "cost_usd": cost, "max_usd": 5.0,
        "started": DemoData.stamp(minutesAgo: minutesAgo),
        "updated": DemoData.stamp(minutesAgo: 1), "runtime_secs": runtime,
        "last_event": lastEvent, "stop_reason": reason ?? NSNull(), "detail": detail ?? NSNull(),
        "link": "beagle://sandbox/\(id)",
      ]
    }

    static var runs: [[String: Any]] {
      [
        run(
          "fix-retry-3f9a", "Fix the retry loop", "running", live: true, round: 3, cost: 1.25,
          minutesAgo: 30, runtime: 1807,
          lastEvent: "agent: backoff is wired in; running the client test"),
        run(
          "add-docs-77c1", "Write the API docs", "blocked", attempt: 2, round: 4, cost: 2.10,
          minutesAgo: 95, runtime: 1500,
          lastEvent: "stopped: blocked_auth, exit 10; pushed sandbox/add-docs-77c1/02-api-docs",
          reason: "blocked_auth", detail: "Claude's token was rejected (401) at round 4."),
        run(
          "old-lint-0b2e", "Lint clean-up", "done", round: 6, cost: 3.50, minutesAgo: 1440,
          runtime: 2700, lastEvent: "stopped: done, exit 0", reason: "done"),
      ]
    }

    static func pr(_ name: String, _ title: String, _ number: Int?) -> [String: Any] {
      [
        "name": name, "title": title, "number": number ?? NSNull(),
        "url": number.map { "https://github.com/acme/widgets/pull/\($0)" } ?? NSNull(),
      ]
    }

    static func traffic(_ host: String, minutesAgo: Double, allowed: Bool = true) -> [String: Any] {
      [
        "time": DemoData.stamp(minutesAgo: minutesAgo), "method": "CONNECT", "host": host,
        "port": "443", "status": allowed ? "200" : "403", "sent": allowed ? 2048 : 310,
        "received": allowed ? 904_192 : 0, "allowed": allowed,
      ]
    }

    static let checkpoint = """
      +++
      attempt = 2
      prs = [101, 102]
      +++

      ## Done

      - Extracted the client module (#101).

      ## In progress

      - 02-api-docs: the endpoint reference is half written.

      ## Blocked by

      - Claude's token was rejected (401) at round 4.

      ## Next

      1. Run `beagle sandbox auth set-claude` on the Mac, then `beagle sandbox resume add-docs-77c1`.
      """

    /// One run's detail: the list's fields plus its checkpoint, stack and traffic.
    static func detail(_ row: [String: Any]) -> [String: Any] {
      var out = row
      let id = row["id"] as? String ?? ""
      out["scout_project"] = id == "fix-retry-3f9a" ? DemoData.project : "sandbox-\(id)"
      out["traffic"] = [
        traffic("github.com", minutesAgo: 28), traffic("api.anthropic.com", minutesAgo: 20),
        traffic("crates.io", minutesAgo: 12),
        traffic("telemetry.example.com", minutesAgo: 6, allowed: false),
      ]
      out["prs_planned"] = false
      switch id {
      case "add-docs-77c1":
        out["checkpoint"] = checkpoint
        out["prs"] = [
          pr("01-extract-client", "move the client into its own module", 101),
          pr("02-api-docs", "write the endpoint reference", 102),
        ]
      case "old-lint-0b2e":
        out["checkpoint"] = "+++\nprs = [98]\n+++\n\n## Done\n\n- Every lint is clean (#98).\n"
        out["prs"] = [pr("01-lint", "fix every clippy lint", 98)]
      default:
        out["checkpoint"] = NSNull()
        out["prs"] = [
          pr("01-retry-policy", "the retry policy", 103),
          pr("02-client-retries", "use it in the client", nil),
        ]
      }
      return out
    }

    /// Answers `method path`, or nil when it isn't a sandbox route.
    static func answer(_ method: String, _ path: String) -> (Int, Any)? {
      let parts = path.split(separator: "/").map(String.init)
      guard method == "GET", parts.count >= 2, parts[0] == "v1", parts[1] == "sandbox" else {
        return nil
      }
      if parts.count == 2 { return (200, ["runs": runs]) }
      if parts.count == 3, let row = runs.first(where: { $0["id"] as? String == parts[2] }) {
        return (200, detail(row))
      }
      return (404, DemoData.error("not_found", "no sandbox \(parts.dropFirst(2).joined())"))
    }
  }
#endif
