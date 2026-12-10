import Foundation

// The tandem JSON `beagle serve` answers (docs/serve-api.md, "Tandem"): the review queue and one
// PR's agent summary and local review comments. Keys arrive in snake_case and are decoded with
// `.convertFromSnakeCase`; timestamps stay RFC 3339 strings, like scout's.
//
// Every enum decodes a value it doesn't know (a newer server) as `.unknown` instead of failing the
// whole response.

/// Where a PR stands in the review queue, as `beagle tandem list` shows it.
nonisolated enum TandemStage: String, Decodable, Sendable, CaseIterable {
  case ready, reviewing, queued, failed, done, merged, closed, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// The agent's verdict, read from the first line of its summary.
nonisolated enum TandemVerdict: String, Decodable, Sendable, CaseIterable {
  case mergeable
  case withSuggestions = "mergeable-with-suggestions"
  case withUnknowns = "mergeable-with-unknowns"
  case notMergeable = "not-mergeable"
  case unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// How much a local review comment matters, as its author rated it.
nonisolated enum TandemSeverity: String, Decodable, Sendable, CaseIterable {
  case info, suggestion, issue, blocker, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// Where a local review comment stands in triage.
nonisolated enum TandemCommentStatus: String, Decodable, Sendable, CaseIterable {
  case open, accepted, rejected, resolved, archived, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// The PR's state on GitHub.
nonisolated enum TandemPRState: String, Decodable, Sendable, CaseIterable {
  case open, closed, merged, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// One PR's screen: `repo` is `owner/name`.
nonisolated struct TandemPRRoute: Hashable, Sendable {
  let repo: String
  let number: Int

  /// `owner/repo#42`.
  var label: String { "\(repo)#\(number)" }

  /// The path of `GET /v1/tandem/prs/{owner}/{repo}/{number}`.
  var segments: [String] {
    ["v1", "tandem", "prs"] + repo.split(separator: "/").map(String.init) + [String(number)]
  }
}

/// `GET /v1/tandem/queue`: the rows `beagle tandem list` prints, in its order (ready first).
nonisolated struct TandemQueue: Decodable, Equatable, Sendable {
  let prs: [TandemQueueRow]
}

/// One queued PR.
nonisolated struct TandemQueueRow: Decodable, Equatable, Sendable, Identifiable {
  /// `owner/name`.
  let repo: String
  let number: Int
  /// `nil` until the PR's details have been fetched.
  let title: String?
  let stage: TandemStage
  /// `nil` before a review has run.
  let verdict: TandemVerdict?
  let openComments: Int
  /// RFC 3339, UTC.
  let requestedAt: String
  let startedAt: String?
  let approved: Bool
  /// Why the review failed (`failed` rows).
  let error: String?

  var id: String { route.label }
  var route: TandemPRRoute { TandemPRRoute(repo: repo, number: number) }
}

/// `GET /v1/tandem/prs/{owner}/{repo}/{number}`: the agent's summary and its local comments.
nonisolated struct TandemPR: Decodable, Equatable, Sendable {
  let repo: String
  let number: Int
  /// `title`, `url`, `state` and `author` are `nil` until the PR's details have been fetched.
  let title: String?
  let url: String?
  let state: TandemPRState?
  let author: String?
  let verdict: TandemVerdict?
  /// `nil` before a review has run.
  let summary: TandemSummary?
  /// Root comments; replies are nested in each.
  let comments: [TandemComment]
}

/// The agent's review summary (Markdown).
nonisolated struct TandemSummary: Decodable, Equatable, Sendable {
  let markdown: String
  let agent: String
  let headSha: String
  /// RFC 3339, UTC.
  let updatedAt: String
}

/// One local review comment; replies have the same shape with no replies of their own.
nonisolated struct TandemComment: Decodable, Equatable, Sendable, Identifiable {
  let id: String
  let path: String
  let line: Int
  let endLine: Int?
  let severity: TandemSeverity
  let status: TandemCommentStatus
  /// Whether it has been posted to GitHub.
  let posted: Bool
  let author: String
  /// What kind of remark it is ("correctness", "tests", …); free-form.
  let tag: String?
  let body: String
  /// A concrete replacement for the anchored lines.
  let suggestion: String?
  /// RFC 3339, UTC.
  let createdAt: String
  let replies: [TandemComment]

  /// `src/hooks.rs:88` or `src/hooks.rs:88-92`.
  var location: String {
    guard let endLine, endLine != line else { return "\(path):\(line)" }
    return "\(path):\(line)-\(endLine)"
  }
}
