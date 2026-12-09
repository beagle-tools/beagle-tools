#if DEBUG
  import Foundation

  /// The demo server's server mode (docs/serve-api.md, Server): `GET /v1/server-mode`, on for
  /// two hours with one checklist warning, and `POST /v1/server-mode/extend`, which moves the end.
  nonisolated enum DemoServerMode {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var extendedHours = 0.0

    /// Answers `method path`, or nil when it isn't a server-mode route.
    static func answer(_ method: String, _ path: String, _ body: Data) -> (Int, Any)? {
      switch (method, path) {
      case ("GET", "/v1/server-mode"):
        return (200, state)
      case ("POST", "/v1/server-mode/extend"):
        guard
          let request = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
          request.count == 1, let hours = (request["hours"] as? NSNumber)?.doubleValue
        else {
          return (400, DemoData.error("bad_request", "the body must be {\"hours\": <number>}"))
        }
        guard hours > 0, hours <= 24 else {
          return (400, DemoData.error("bad_request", "hours must be more than 0 and at most 24"))
        }
        lock.withLock { extendedHours += hours }
        return (200, state)
      case (_, "/v1/server-mode"), (_, "/v1/server-mode/extend"):
        return (405, DemoData.error("method_not_allowed", "\(method) isn't allowed here"))
      default:
        return nil
      }
    }

    /// On for two hours plus whatever was extended, started a minute ago.
    static var state: [String: Any] {
      let left = 7140 + Int(lock.withLock { extendedHours } * 3600)
      return [
        "on": true, "since": DemoData.stamp(minutesAgo: 1),
        "until": DemoData.stamp(minutesAgo: -Double(left) / 60),
        "seconds_left": left, "lid": false,
        "startup": ["file": "run.sh", "running": true],
        "checks": [
          "checked_at": DemoData.stamp(minutesAgo: 1), "ok": 3,
          "warnings": ["certificate: 9 days left"], "failures": [],
        ],
      ]
    }
  }
#endif
