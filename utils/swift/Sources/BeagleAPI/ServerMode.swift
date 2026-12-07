import Foundation

/// `GET /v1/server-mode`: whether `beagle server-mode` keeps the Mac awake as a server
/// (docs/serve-api.md, "Server").
public struct ServerMode: Decodable, Equatable, Sendable {
  /// The `--start-up` file a session runs.
  public struct Startup: Decodable, Equatable, Sendable {
    /// Its file name, never its path.
    public let file: String
    /// It is still running.
    public let running: Bool

    /// A startup file (for tests and previews).
    public init(file: String, running: Bool) {
      self.file = file
      self.running = running
    }
  }

  /// The checklist as the Mac last printed it.
  public struct Checks: Decodable, Equatable, Sendable {
    /// When it ran (RFC 3339).
    public let checkedAt: String
    /// How many lines passed.
    public let ok: Int
    /// The `⚠` lines.
    public let warnings: [String]
    /// The `✗` lines.
    public let failures: [String]

    /// A checklist (for tests and previews).
    public init(checkedAt: String, ok: Int, warnings: [String], failures: [String]) {
      self.checkedAt = checkedAt
      self.ok = ok
      self.warnings = warnings
      self.failures = failures
    }
  }

  /// A session is running.
  public let on: Bool
  /// When it started (RFC 3339), nil when off.
  public let since: String?
  /// When its timer ends it (RFC 3339), nil when off or when it runs until `off`.
  public let until: String?
  /// Seconds until it ends, counted on the Mac; nil when off or without an end.
  public let secondsLeft: Int?
  /// Started with `--lid`: it stays awake with the lid closed.
  public let lid: Bool
  /// The startup file, if any.
  public let startup: Startup?
  /// The last checklist, if one ran.
  public let checks: Checks?

  /// A server-mode answer (for tests, previews and the demo server).
  public init(
    on: Bool, since: String? = nil, until: String? = nil, secondsLeft: Int? = nil,
    lid: Bool = false, startup: Startup? = nil, checks: Checks? = nil
  ) {
    self.on = on
    self.since = since
    self.until = until
    self.secondsLeft = secondsLeft
    self.lid = lid
    self.startup = startup
    self.checks = checks
  }

  /// One line for a glance: `Server mode: on · 2h left`, `Server mode: on`, `Server mode: off`.
  public var summary: String {
    guard on else { return "Server mode: off" }
    guard let secondsLeft else { return "Server mode: on" }
    return "Server mode: on · \(Self.left(secondsLeft))"
  }

  /// `2h left` from an hour on (to the nearest hour), `25m left` below, `ending now` at 0.
  public static func left(_ seconds: Int) -> String {
    if seconds <= 0 { return "ending now" }
    if seconds >= 3600 { return "\((seconds + 1800) / 3600)h left" }
    return "\(max(1, (seconds + 59) / 60))m left"
  }
}

extension BeagleAPI {
  /// `GET /v1/server-mode`.
  public func serverMode() async throws -> ServerMode {
    try await get(["v1", "server-mode"])
  }
}
