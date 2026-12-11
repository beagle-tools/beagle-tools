import Foundation

// The sandbox JSON `beagle serve` answers (docs/serve-api.md, "Sandbox"): every run, and one run's
// checkpoint, PR stack and recent proxy traffic. Keys arrive in snake_case and are decoded with
// `.convertFromSnakeCase`; timestamps stay RFC 3339 strings, like scout's.

/// Where a run is, as the `beagle sandbox` TUI says it.
///
/// A status from a newer server decodes as `.unknown` instead of failing the whole response.
nonisolated enum SandboxStatus: String, Decodable, Sendable, CaseIterable {
  case starting, running, stopping, blocked, done, stopped, killed, failed, orphaned, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// One run's screen.
nonisolated struct SandboxRunRoute: Hashable, Sendable {
  let id: String
  /// The plan's title, or the id until the run loads.
  let title: String
}

/// `GET /v1/sandbox`: every run, newest start first.
nonisolated struct SandboxRuns: Decodable, Equatable, Sendable {
  let runs: [SandboxRun]
}

/// One run, as the list shows it.
nonisolated struct SandboxRun: Decodable, Equatable, Sendable, Identifiable {
  let id: String
  /// The plan's title.
  let title: String
  let status: SandboxStatus
  /// Whether the runner is (or should be) working on it.
  let live: Bool
  /// 1 for a new run; each resume adds one.
  let attempt: Int
  /// Rounds so far and the cap, across attempts.
  let round: Int
  let maxRounds: Int
  /// Spend so far and the budget, in US dollars.
  let costUsd: Double
  let maxUsd: Double
  /// This attempt's start and last write (RFC 3339), nil when unknown.
  let started: String?
  let updated: String?
  /// Seconds run across every attempt.
  let runtimeSecs: Int
  /// The newest `runner.log` line, scrubbed.
  let lastEvent: String
  /// `done`, `blocked_auth`, `budget`, … once it has stopped.
  let stopReason: String?
  /// The stop's detail, scrubbed.
  let detail: String?

  var route: SandboxRunRoute { SandboxRunRoute(id: id, title: title) }
}

/// `GET /v1/sandbox/{id}`: the list's fields plus the checkpoint, the PR stack and the traffic.
nonisolated struct SandboxRunDetail: Decodable, Equatable, Sendable {
  let run: SandboxRun
  /// `checkpoint.md` (markdown with its `+++` frontmatter), nil before the first stop.
  let checkpoint: String?
  /// The stack, in order.
  let prs: [SandboxPR]
  /// `prs` are the plan's: nothing is opened yet.
  let prsPlanned: Bool
  /// The scout project the runner mirrors progress into: its own, or the lead's.
  let scoutProject: String?
  /// The lead's task (`NN-slug`) the run reports into; nil when it has its own project.
  let scoutTask: String?
  /// The last proxy rows, oldest first.
  let traffic: [SandboxTraffic]

  private enum CodingKeys: String, CodingKey {
    case checkpoint, prs, prsPlanned, scoutProject, scoutTask, traffic
  }

  init(from decoder: Decoder) throws {
    run = try SandboxRun(from: decoder)
    let c = try decoder.container(keyedBy: CodingKeys.self)
    checkpoint = try c.decodeIfPresent(String.self, forKey: .checkpoint)
    prs = try c.decodeIfPresent([SandboxPR].self, forKey: .prs) ?? []
    prsPlanned = try c.decodeIfPresent(Bool.self, forKey: .prsPlanned) ?? false
    scoutProject = try c.decodeIfPresent(String.self, forKey: .scoutProject)
    scoutTask = try c.decodeIfPresent(String.self, forKey: .scoutTask)
    traffic = try c.decodeIfPresent([SandboxTraffic].self, forKey: .traffic) ?? []
  }

  /// The checkpoint's Markdown without its `+++` frontmatter; nil when there is none.
  var checkpointBody: String? {
    guard let checkpoint else { return nil }
    let body = Self.withoutFrontmatter(checkpoint).trimmingCharacters(in: .whitespacesAndNewlines)
    return body.isEmpty ? nil : body
  }

  /// `text` without a leading `+++ … +++` block.
  static func withoutFrontmatter(_ text: String) -> String {
    let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
    guard lines.first?.trimmingCharacters(in: .whitespaces) == "+++",
      let end = lines.dropFirst().firstIndex(where: {
        $0.trimmingCharacters(in: .whitespaces) == "+++"
      })
    else { return text }
    return lines[(end + 1)...].joined(separator: "\n")
  }
}

/// One PR of the stack.
nonisolated struct SandboxPR: Decodable, Equatable, Sendable, Identifiable {
  /// The plan's `NN-slug`.
  let name: String
  /// What it holds.
  let title: String
  /// Set once the PR is opened.
  let number: Int?
  let url: String?

  var id: String { name }
}

/// One proxy access-log row.
nonisolated struct SandboxTraffic: Decodable, Equatable, Sendable {
  let time: String
  let method: String
  let host: String
  let port: String
  let status: String
  let sent: Int
  let received: Int
  /// Whether the proxy let it through.
  let allowed: Bool
}
