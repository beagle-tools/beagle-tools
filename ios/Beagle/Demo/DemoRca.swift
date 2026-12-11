#if DEBUG
  import Foundation

  /// The demo server's RCA routes (docs/serve-api.md, RCA): `GET /v1/rca`, `/v1/rca/{id}`,
  /// `…/sections/{name}` and `…/diagrams/{n}`.
  ///
  /// Four active RCAs (one per severity from critical to low, open ones first, one finished), one
  /// archived, and one folder that failed to load. The finished one has every section, tickets,
  /// PRs and a wide diagram; the investigating one has only a summary and a log.
  nonisolated enum DemoRca {
    static let full = "2026-05-12-checkout-timeouts"
    static let sparse = "2026-12-01-queue-backlog"

    static func answer(_ method: String, _ path: String) -> (Int, Any)? {
      guard method == "GET", path == "/v1/rca" || path.hasPrefix("/v1/rca/") else { return nil }
      if path == "/v1/rca" {
        return (200, ["rcas": rows, "broken": [broken], "warnings": []])
      }
      let parts = path.dropFirst("/v1/rca/".count).split(separator: "/").map(String.init)
      guard let id = parts.first, let row = rows.first(where: { $0["id"] as? String == id }) else {
        return (404, DemoData.error("not_found", "no RCA `\(parts.first ?? "")`"))
      }
      let written = sections[id] ?? [:]
      switch parts.count {
      case 1:
        return (200, detail(row, id: id, written: written))
      case 3 where parts[1] == "sections":
        guard let markdown = written[parts[2]], let title = titles[parts[2]] else {
          return (404, DemoData.error("not_found", "`\(id)` has no \(parts[2]) yet"))
        }
        return (200, ["id": id, "name": parts[2], "title": title, "markdown": markdown])
      case 3 where parts[1] == "diagrams" && id == full && parts[2] == "1":
        return (200, ["name": "01-request-path.txt", "text": diagram, "ansi": diagram])
      default:
        return (404, DemoData.error("not_found", "no endpoint \(path)"))
      }
    }

    static func detail(_ row: [String: Any], id: String, written: [String: String]) -> [String: Any]
    {
      [
        "rca": row,
        "tickets": id == full ? ["https://tracker.example.com/ABC-123"] : [],
        "sections": order.map { name in
          ["name": name, "title": titles[name] ?? name, "present": written[name] != nil]
        },
        "diagrams": id == full ? ["01-request-path.txt"] : [],
      ]
    }

    /// The TUI's tab order.
    static let order = [
      "summary", "timeline", "root-cause", "impact", "remediation", "commands", "final-review",
      "notes", "log",
    ]

    static let titles = [
      "summary": "Summary", "timeline": "Timeline", "root-cause": "Root Cause",
      "impact": "Impact", "remediation": "Fix", "commands": "Commands",
      "final-review": "Final Review", "notes": "Notes", "log": "Log",
    ]

    static var rows: [[String: Any]] {
      [
        row(
          sparse, "Job queue backlog after a worker deploy", "critical", "investigating",
          created: DemoData.stamp(minutesAgo: 50), systems: ["worker", "job-queue"]),
        row(
          "2026-11-20-login-errors", "Login errors after a session-store failover", "medium",
          "review", created: "2026-11-20T15:40:00Z", systems: ["auth", "session-store"],
          prs: ["https://github.com/acme/widgets/pull/57"]),
        row(
          "2026-11-02-stale-cache", "Stale prices served from the edge cache", "low", "agent",
          created: "2026-11-02T08:00:00Z", systems: ["edge-cache"]),
        row(
          full, "Checkout timeouts during a config rollout", "high", "finished",
          created: "2026-05-12T14:03:00Z", systems: ["checkout-api", "config-service"],
          prs: [
            "https://github.com/acme/widgets/pull/42", "https://github.com/acme/widgets/pull/43",
          ], published: true),
        row(
          "2026-10-01-dns-blip", "A short DNS blip for internal names", "info", "finished",
          created: "2026-10-01T12:00:00Z", systems: ["dns"], archived: true),
      ]
    }

    static func row(
      _ id: String, _ title: String, _ severity: String, _ status: String, created: String,
      systems: [String], prs: [String] = [], published: Bool = false, archived: Bool = false
    ) -> [String: Any] {
      [
        "id": id, "title": title, "severity": severity, "status": status, "created": created,
        "updated": NSNull(), "systems": systems, "tags": [], "prs": prs, "published": published,
        "published_at": published ? "2026-05-14T10:00:00Z" : NSNull(), "archived": archived,
      ]
    }

    static var broken: [String: Any] {
      [
        "dir": "half-written", "reason": "rca.toml: missing field `title`",
      ]
    }

    static let sections: [String: [String: String]] = [
      sparse: [
        "summary":
          "# Summary\n\nThe job queue grows by about 2,000 jobs a minute. Still looking.\n",
        "log": "# Log\n\n- 09:12 opened\n- 09:20 workers healthy, queue depth still rising\n",
      ],
      "2026-11-20-login-errors": [
        "summary": "# Summary\n\nSome sign-ins failed for 12 minutes during a failover.\n",
        "root-cause": "# Root Cause\n\nSession writes had no retry.\n",
        "remediation": "# Fix\n\n- Retry a session write once after 200 ms.\n",
      ],
      "2026-11-02-stale-cache": ["summary": "# Summary\n\nPrice changes took an hour to show.\n"],
      "2026-10-01-dns-blip": ["summary": "# Summary\n\nInternal names failed for 40 seconds.\n"],
      full: [
        "summary": """
        # Summary

        For 34 minutes, about **8%** of checkout attempts timed out after a configuration
        rollout shrank a connection pool below what peak traffic needed. Rolling back fixed it.
        """,
        "timeline":
          "# Timeline\n\n- 14:03 alerts fire\n- 14:20 rollout found\n- 14:37 rolled back\n",
        "root-cause": """
        # Root Cause

        1. Requests waited on a database connection that never became free.
        2. A rollout meant for a smaller environment set the pool size in production.
        """,
        "impact": "# Impact\n\nAbout 8% of checkout attempts timed out; none were lost.\n",
        "remediation": "# Fix\n\n- Roll back the pool size.\n- Check pool sizes against traffic.\n",
        "commands":
          "# Commands\n\n```sh\nkubectl -n checkout rollout undo deploy/checkout-api\n```\n",
        "final-review": "# Final Review\n\n- [x] Rollback verified\n- [x] Check added to CI\n",
        "notes": "# Notes\n\nThe staging pool size is fine for staging.\n",
        "log": "# Log\n\n- 14:03 opened\n- 14:40 fixing → review\n",
      ],
    ]

    static let diagram = """
              BEFORE (during the incident)                 AFTER (resolved)

        client ─▶ checkout-api ─▶ [pool: too small] BUG    client ─▶ checkout-api ─▶ [pool: right-sized] OK
                       │              waiting…                            │              free connection
                       ▼                                                  ▼
                   timeout (8% of attempts)                          order placed

      """
  }
#endif
