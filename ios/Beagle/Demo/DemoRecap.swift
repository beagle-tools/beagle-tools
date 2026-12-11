#if DEBUG
  import Foundation

  /// The demo server's recap routes (docs/serve-api.md, Recap): `GET /v1/recap` with a recap per
  /// state (and an archive), and each recap's `/v1/recap/{id}`, `/diff` and `/comments`.
  ///
  /// acme/widgets#42 is the full one: a write-up, a wide diagram, a multi-file diff of about two
  /// thousand lines (cut, as if over 2 MB) and threads of every kind, with and without an agent
  /// review. acme/widgets#45 has nothing yet: no write-up, no diff, comments never synced.
  nonisolated enum DemoRecap {
    static var open: [[String: Any]] {
      [
        row("acme/widgets", 44, "ABC-130: draft the retry dashboard", "draft", 60, "ABC-130"),
        row("acme/widgets", 42, "ABC-123: retry webhook deliveries", "open", 1500, "ABC-123"),
        row("acme/widgets", 45, "Speed up the importer", "open", 30, nil),
        row("acme/docs-site", 7, "Fix broken links in the guide", "merged", 2900, nil),
        row("acme/widgets", 38, "Try a second queue", "closed", 9000, nil),
      ]
    }

    static var archived: [[String: Any]] {
      [
        row("acme/widgets", 30, "ABC-100: bump the retry limit", "merged", 40_000, "ABC-100"),
        row("acme/docs-site", 3, "Add a getting-started page", "merged", 50_000, nil),
      ]
    }

    static func row(
      _ repo: String, _ number: Int, _ title: String, _ state: String, _ minutesAgo: Double,
      _ ticket: String?
    ) -> [String: Any] {
      let name = repo.split(separator: "/").last.map(String.init) ?? repo
      return [
        "id": "\(name)-\(number)", "repo": repo, "number": number, "title": title,
        "state": state, "ticket": ticket ?? NSNull(),
        "created": DemoData.stamp(minutesAgo: minutesAgo),
        "url": "https://github.com/\(repo)/pull/\(number)",
      ]
    }

    static let summary = """
      ## TL;DR

      Webhook deliveries that fail are **retried with exponential backoff** instead of being \
      dropped, up to five times.

      ## What changed

      - `src/hooks.rs` retries a failed delivery through `Backoff`.
      - `src/retry.rs` is new: the backoff policy and its schedule.
      - The old in-memory queue (`src/legacy_queue.rs`) is gone.

      ## Why

      A receiver that was down for a minute lost every event sent in that minute.
      """

    static let wideDiagram = """
       deliver ──▶ webhook endpoint ──▶ 2xx? ──yes──▶ done
                                          │
                                          no
                                          ▼
                         wait 1s, 2s, 4s, 8s, 16s (Backoff) ──▶ deliver again (up to 5 times) ──▶ give up, log the event, page the owner
      """

    /// One recap: the full one for acme/widgets#42, the rest with a short write-up or none.
    static func detail(_ row: [String: Any], archived: Bool) -> [String: Any] {
      let id = row["id"] as? String ?? ""
      let state = row["state"] as? String ?? "open"
      let full = id == "widgets-42"
      let bare = id == "widgets-45" || state == "draft"
      return [
        "id": id, "archived": archived,
        "manifest": [
          "repo": row["repo"] ?? "", "number": row["number"] ?? 0, "title": row["title"] ?? "",
          "url": row["url"] ?? "", "state": state, "author": "octocat",
          "branch": bare ? NSNull() : "retry-webhooks", "base": bare ? NSNull() : "main",
          "ticket": row["ticket"] ?? NSNull(),
          "ticket_url": (row["ticket"] as? String).map { "https://tracker.example.com/\($0)" }
            ?? NSNull(),
          "additions": full ? 1_402 : 40, "deletions": full ? 214 : 2, "files": full ? 14 : 3,
          "created": row["created"] ?? NSNull(), "updated": DemoData.stamp(minutesAgo: 20),
          "merged_at": state == "merged" ? DemoData.stamp(minutesAgo: 1400) : NSNull(),
        ] as [String: Any],
        "summary": bare ? "" : full ? summary : "## TL;DR\n\n\(row["title"] ?? "")\n",
        "diagrams": full
          ? [
            ["name": "01-retry-loop", "text": wideDiagram + "\n", "ansi": wideDiagram + "\n"],
            ["name": "02-states", "text": "queued ──▶ sent ──▶ acked\n", "ansi": ""],
          ] : [],
        "warnings": [],
      ]
    }

    /// The big diff: a modified file with hunks, a new file of 1,200 lines, ten new test files, a
    /// rename, a deletion, a binary and a very long line.
    static var bigDiff: String {
      var out: [String] = [
        "diff --git a/src/hooks.rs b/src/hooks.rs", "index 3f1a2b4..9c8d7e6 100644",
        "--- a/src/hooks.rs", "+++ b/src/hooks.rs",
        "@@ -1,4 +1,5 @@", " use crate::http::Client;", "+use crate::retry::Backoff;",
        " use crate::store::Event;", " ", " pub struct Hook {",
        "@@ -85,3 +86,5 @@ fn deliver(hook: &Hook) -> Result<()> {",
        "     let body = hook.payload();", "-    send(body)",
        "+    let backoff = Backoff::new(5);", "+    backoff.retry(|| send(body))", " }",
        "\\ No newline at end of file",
      ]
      out += [
        "diff --git a/src/retry.rs b/src/retry.rs", "new file mode 100644",
        "--- /dev/null", "+++ b/src/retry.rs", "@@ -0,0 +1,1200 @@",
      ]
      for line in 1...1_200 {
        out.append(
          line % 10 == 1
            ? "+/// Step \(line / 10): wait, then try the delivery again."
            : "+    let wait_\(line) = base * 2u64.pow(attempt.min(\(line % 7))); // step \(line)")
      }
      for test in 1...10 {
        out += [
          "diff --git a/tests/retry_\(test).rs b/tests/retry_\(test).rs", "new file mode 100644",
          "--- /dev/null", "+++ b/tests/retry_\(test).rs", "@@ -0,0 +1,18 @@",
        ]
        out += (1...18).map { "+    assert_eq!(schedule(\(test)).nth(\($0)), Some(\($0 * test)));" }
      }
      out += [
        "diff --git a/docs/retry.md b/docs/webhooks/retry.md", "similarity index 88%",
        "rename from docs/retry.md", "rename to docs/webhooks/retry.md",
        "--- a/docs/retry.md", "+++ b/docs/webhooks/retry.md", "@@ -1,3 +1,3 @@",
        "-# Retries", "+# Webhook retries", " ", " Failed deliveries are retried.",
        "diff --git a/src/legacy_queue.rs b/src/legacy_queue.rs", "deleted file mode 100644",
        "--- a/src/legacy_queue.rs", "+++ /dev/null", "@@ -1,200 +0,0 @@",
      ]
      out += (1...200).map { "-    // the old queue, line \($0)" }
      out += [
        "diff --git a/assets/retry-chart.png b/assets/retry-chart.png", "new file mode 100644",
        "Binary files /dev/null and b/assets/retry-chart.png differ",
        "diff --git a/config/retry.toml b/config/retry.toml", "--- a/config/retry.toml",
        "+++ b/config/retry.toml", "@@ -1,2 +1,2 @@", " [retry]",
        "-schedule = [1, 2, 4]",
        "+schedule = [1, 2, 4, 8, 16] # seconds between attempts; a receiver that is still down "
          + "after the fifth attempt gets its event logged and its owner paged, see docs/webhooks",
      ]
      return out.joined(separator: "\n") + "\n"
    }

    static func comment(
      _ id: String, _ author: String, _ minutesAgo: Double, _ body: String, bot: Bool = false,
      context: Bool = false
    ) -> [String: Any] {
      [
        "id": id, "author": author, "bot": bot, "context": context,
        "created": DemoData.stamp(minutesAgo: minutesAgo), "body": body,
        "url": "https://github.com/acme/widgets/pull/42#discussion_r\(id)",
      ]
    }

    static func thread(
      _ id: String, _ kind: String, place: String, path: String? = nil, line: Int? = nil,
      resolved: Bool = false, outdated: Bool = false, state: String? = nil, read: Bool,
      _ comments: [[String: Any]], review: [String: Any]? = nil
    ) -> [String: Any] {
      [
        "id": id, "kind": kind, "path": path ?? NSNull(), "line": line ?? NSNull(),
        "resolved": resolved, "outdated": outdated, "state": state ?? NSNull(), "place": place,
        "read": read, "comments": comments, "review": review ?? NSNull(),
      ]
    }

    static var threads: [[String: Any]] {
      [
        thread(
          "c-5", "conversation", place: "conversation", read: true,
          [
            comment("5", "ci-bot[bot]", 300, "Build passed.", bot: true, context: true),
            comment("6", "hubot", 280, "Looks good overall, one question on the cap."),
          ]),
        thread(
          "t-901", "inline", place: "src/hooks.rs:88", path: "src/hooks.rs", line: 88,
          read: false,
          [
            comment("901", "hubot", 90, "Should this **back off**? A dead endpoint is hit hard."),
            comment("902", "octocat", 40, "Yes, adding `Backoff` with a cap of 5."),
          ],
          review: [
            "in_short": "Yes: the reply already adds a backoff, but cap the **total** wait too.",
            "markdown": "## Detail\n\nCap the total wait so a dead endpoint gives up within a "
              + "minute.\n\n- `Backoff::new(5)` caps attempts\n- nothing caps the time",
            "current": false,
          ]),
        thread(
          "t-910", "inline", place: "src/retry.rs", path: "src/retry.rs", resolved: true,
          outdated: true, read: false,
          [comment("910", "hubot", 120, "Nit: name it `max_attempts`.")],
          review: [
            "in_short": "Renamed; nothing left to do.",
            "markdown": "## Detail\n\nThe field is `max_attempts` now.", "current": true,
          ]),
        thread(
          "r-77", "review", place: "review · approved", state: "APPROVED", read: false,
          [comment("77", "hubot", 30, "Ship it.")]),
        thread(
          "r-70", "review", place: "review · changes requested", state: "CHANGES_REQUESTED",
          read: true,
          [comment("70", "monalisa", 200, "Please add a test for the backoff schedule.")],
          review: [
            "in_short": "Done: `tests/retry_1.rs` pins the schedule.", "markdown": "",
            "current": true,
          ]),
      ]
    }

    static func comments(_ id: String) -> [String: Any] {
      let synced = id != "widgets-45"
      return [
        "id": id, "fetched": synced ? DemoData.stamp(minutesAgo: 3) : NSNull(),
        "threads": id == "widgets-42" ? threads : [],
      ]
    }

    static func diff(_ id: String) -> [String: Any] {
      switch id {
      case "widgets-42": ["id": id, "diff": bigDiff, "truncated": true]
      case "widgets-45": ["id": id, "diff": "", "truncated": false]
      default:
        [
          "id": id, "truncated": false,
          "diff": "diff --git a/README.md b/README.md\n--- a/README.md\n+++ b/README.md\n"
            + "@@ -1,2 +1,2 @@\n # Widgets\n-Old intro.\n+A new intro.\n",
        ]
      }
    }

    /// Answers `method path?query`, or nil when it isn't a recap route.
    static func answer(_ method: String, _ path: String, _ query: String?) -> (Int, Any)? {
      let parts = path.split(separator: "/").map(String.init)
      guard method == "GET", parts.count >= 2, parts[0] == "v1", parts[1] == "recap" else {
        return nil
      }
      if parts.count == 2 {
        let shelf = query?.contains("archived=true") == true
        return (200, ["recaps": shelf ? archived : open, "warnings": []])
      }
      let id = parts[2]
      let found =
        open.first { $0["id"] as? String == id }.map { ($0, false) }
        ?? archived.first { $0["id"] as? String == id }.map { ($0, true) }
      guard let found else { return (404, DemoData.error("not_found", "no recap \(id)")) }
      switch parts.count {
      case 3: return (200, detail(found.0, archived: found.1))
      case 4 where parts[3] == "diff": return (200, diff(id))
      case 4 where parts[3] == "comments": return (200, comments(id))
      default: return (404, DemoData.error("not_found", "no route \(path)"))
      }
    }
  }
#endif
