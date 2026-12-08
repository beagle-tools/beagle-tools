#if DEBUG
  import Foundation

  /// The demo server's `/v1/rex/events` (docs/serve-api.md, Rex): two sessions, newest first.
  ///
  /// It ignores `?session=`; the event list keeps only the session it shows.
  nonisolated enum DemoRex {
    static let session = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b"
    static let otherSession = "session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c"

    static var events: [String: Any] {
      [
        "events": [
          event(
            "3", minutesAgo: 2, "blocked", session, "widgets-api", tab: "agent",
            title: "Claude needs your permission",
            body: "Claude wants to run:\n  cargo test --workspace\nAllow? (y/n)"),
          event(
            "2", minutesAgo: 15, "done", otherSession, "docs-site", tab: "",
            title: "Claude is done",
            body: "Rewrote the getting-started page and fixed two broken links."),
          event(
            "1", minutesAgo: 40, "done", session, "widgets-api", tab: "agent",
            title: "Claude is done",
            body: "Added the allowlist migration. Tests pass:\n  42 passed; 0 failed"),
        ]
      ]
    }

    static func event(
      _ id: String, minutesAgo: Double, _ kind: String, _ session: String, _ name: String,
      tab: String, title: String, body: String
    ) -> [String: Any] {
      [
        "id": id, "time": DemoData.stamp(minutesAgo: minutesAgo), "kind": kind,
        "session": session, "session_name": name, "tab": tab, "title": title, "subtitle": "",
        "body": body,
      ]
    }
  }
#endif
