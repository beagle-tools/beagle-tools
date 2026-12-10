#if DEBUG
  import Foundation

  /// The demo server's tandem routes (docs/serve-api.md, Tandem): `GET /v1/tandem/queue` with one
  /// PR per stage, and `GET /v1/tandem/prs/{owner}/{repo}/{n}` for each of them; acme/widgets#42
  /// has a summary, comments on two files and a reply, acme/docs-site#7 hasn't been reviewed.
  nonisolated enum DemoTandem {
    static var queue: [String: Any] {
      [
        "prs": [
          row(
            "acme/widgets", 42, "ABC-123: retry webhook deliveries", "ready", 30, 2,
            verdict: "mergeable-with-suggestions"),
          row("acme/widgets", 43, "Speed up the importer", "reviewing", 12, 0),
          row("acme/docs-site", 7, nil, "queued", 5, 0, started: false),
          row(
            "acme/widgets", 40, "Drop the legacy cache", "failed", 180, 0,
            error: "agent exited 1: rate limited"),
          row(
            "acme/widgets", 38, "Bump the toolchain", "merged", 1440, 0, verdict: "mergeable",
            approved: true),
        ]
      ]
    }

    static func row(
      _ repo: String, _ number: Int, _ title: String?, _ stage: String, _ minutesAgo: Double,
      _ openComments: Int, verdict: String? = nil, started: Bool = true, approved: Bool = false,
      error: String? = nil
    ) -> [String: Any] {
      [
        "repo": repo, "number": number, "title": title ?? NSNull(), "stage": stage,
        "verdict": verdict ?? NSNull(), "open_comments": openComments,
        "requested_at": DemoData.stamp(minutesAgo: minutesAgo),
        "started_at": started ? DemoData.stamp(minutesAgo: minutesAgo - 1) : NSNull(),
        "approved": approved, "error": error ?? NSNull(),
      ]
    }

    static let summary = """
      **Mergeable with suggestions** — the retry loop works, but it needs a cap.

      ## What changed

      - Failed webhook deliveries are retried with backoff
      - A new `retry.rs` holds the policy

      ## Before merging

      Cap the attempts so a dead endpoint can't retry forever.
      """

    static func comment(
      _ id: String, _ path: String, _ line: Int, endLine: Int? = nil, _ severity: String,
      _ status: String, author: String = "claude", tag: String? = nil, posted: Bool = false,
      _ body: String, suggestion: String? = nil, minutesAgo: Double,
      replies: [[String: Any]] = []
    ) -> [String: Any] {
      [
        "id": id, "path": path, "line": line, "end_line": endLine ?? NSNull(),
        "severity": severity, "status": status, "posted": posted, "author": author,
        "tag": tag ?? NSNull(), "body": body, "suggestion": suggestion ?? NSNull(),
        "created_at": DemoData.stamp(minutesAgo: minutesAgo), "replies": replies,
      ]
    }

    static var comments: [[String: Any]] {
      [
        comment(
          "6f1e0a2c", "src/hooks.rs", 88, "issue", "open", tag: "correctness",
          "This retries without a cap, so a dead endpoint is retried **forever**.",
          minutesAgo: 25,
          replies: [
            comment(
              "7a2b3c4d", "src/hooks.rs", 88, "info", "open", author: "octocat",
              "Good catch, capping at 5.", minutesAgo: 10)
          ]),
        comment(
          "9d4e5f60", "src/hooks.rs", 120, "info", "accepted", tag: "tests",
          "A test for the backoff schedule would pin this down.", minutesAgo: 24),
        comment(
          "8c3d4e5f", "src/retry.rs", 10, endLine: 14, "suggestion", "open", posted: true,
          "Name this `max_attempts`.", suggestion: "let max_attempts = 5;", minutesAgo: 24),
      ]
    }

    /// One PR's review; `reviewed` adds the summary and comments of acme/widgets#42.
    static func pr(_ queued: [String: Any], reviewed: Bool) -> [String: Any] {
      let repo = queued["repo"] as? String ?? ""
      let number = queued["number"] as? Int ?? 0
      let fetched = !(queued["title"] is NSNull)
      let stage = queued["stage"] as? String
      return [
        "repo": repo, "number": number, "title": queued["title"] ?? NSNull(),
        "url": fetched ? "https://github.com/\(repo)/pull/\(number)" : NSNull(),
        "state": fetched ? (stage == "merged" ? "merged" : "open") : NSNull(),
        "author": fetched ? "octocat" : NSNull(), "verdict": queued["verdict"] ?? NSNull(),
        "summary": reviewed
          ? [
            "markdown": summary, "agent": "claude", "head_sha": "4be1c0d",
            "updated_at": DemoData.stamp(minutesAgo: 25),
          ] : NSNull(),
        "comments": reviewed ? comments : [],
      ]
    }

    /// Answers `method path`, or nil when it isn't a tandem route.
    static func answer(_ method: String, _ path: String) -> (Int, Any)? {
      let parts = path.split(separator: "/").map(String.init)
      guard method == "GET", parts.count >= 3, parts[0] == "v1", parts[1] == "tandem" else {
        return nil
      }
      if parts.count == 3, parts[2] == "queue" { return (200, queue) }
      let rows = queue["prs"] as? [[String: Any]] ?? []
      if parts.count == 6, parts[2] == "prs",
        let row = rows.first(where: {
          $0["repo"] as? String == "\(parts[3])/\(parts[4])"
            && ($0["number"] as? Int).map(String.init) == parts[5]
        })
      {
        return (200, pr(row, reviewed: parts[5] == "42"))
      }
      return (404, DemoData.error("not_found", "no tandem review for \(path)"))
    }
  }
#endif
