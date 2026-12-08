#if DEBUG
  import Foundation

  /// The demo server's rex routes (docs/serve-api.md, Rex): `GET /v1/rex/sessions` with one
  /// session that needs you and one that is done, and `POST /v1/rex/sessions/<id>/open`.
  nonisolated enum DemoRex {
    static let session = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b"
    static let otherSession = "session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c"

    private static let lock = NSLock()
    nonisolated(unsafe) private static var openedSessions: [String] = []

    /// The sessions an open request named, oldest first.
    static var opened: [String] { lock.withLock { openedSessions } }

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
    ///
    /// `path` arrives percent-encoded, so the session id is decoded before it is looked up.
    static func answer(_ method: String, _ path: String) -> (Int, Any)? {
      let parts = path.split(separator: "/").map(String.init)
      guard parts.count >= 3, parts[0] == "v1", parts[1] == "rex", parts[2] == "sessions" else {
        return nil
      }
      switch (method, parts.count) {
      case ("GET", 3):
        return (200, sessions)
      case ("POST", 5) where parts[4] == "open":
        let id = parts[3].removingPercentEncoding ?? parts[3]
        guard [session, otherSession].contains(id) else {
          return (404, DemoData.error("not_found", "no rex session \(id)"))
        }
        lock.withLock { openedSessions.append(id) }
        return (202, ["queued": true])
      default:
        return (404, DemoData.error("not_found", "no route \(path)"))
      }
    }
  }
#endif
