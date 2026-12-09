#if DEBUG
  import Foundation

  /// The demo server's rex route (docs/serve-api.md, Rex): `GET /v1/rex/sessions` with one
  /// session that needs you and one that is done.
  nonisolated enum DemoRex {
    static let session = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b"
    static let otherSession = "session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c"

    static var sessions: [String: Any] {
      [
        "sessions": [
          row(
            session, "widgets-api", tab: "agent", "blocked", minutesAgo: 2,
            title: "Claude needs your permission",
            body: "Claude wants to run:\n  cargo test --workspace\nAllow? (y/n)"),
          row(
            otherSession, "docs-site", tab: "", "done", minutesAgo: 15,
            title: "Claude is done",
            body: "Rewrote the getting-started page and fixed two broken links."),
        ]
      ]
    }

    static func row(
      _ id: String, _ name: String, tab: String, _ state: String, minutesAgo: Double,
      title: String, body: String
    ) -> [String: Any] {
      [
        "session": id, "session_name": name, "tab": tab, "state": state,
        "time": DemoData.stamp(minutesAgo: minutesAgo), "title": title, "subtitle": "",
        "body": body,
      ]
    }

    /// Answers `method path`, or nil when it isn't a rex route.
    static func answer(_ method: String, _ path: String) -> (Int, Any)? {
      let parts = path.split(separator: "/").map(String.init)
      guard parts.count >= 3, parts[0] == "v1", parts[1] == "rex", parts[2] == "sessions" else {
        return nil
      }
      switch (method, parts.count) {
      case ("GET", 3):
        return (200, sessions)
      default:
        return (404, DemoData.error("not_found", "no route \(path)"))
      }
    }
  }
#endif
