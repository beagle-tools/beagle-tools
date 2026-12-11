import Foundation

// The recap JSON `beagle serve` answers (docs/serve-api.md, "Recap"): the list, one recap's
// manifest, write-up and diagrams, its diff, and its comment threads. Keys arrive in snake_case and
// are decoded with `.convertFromSnakeCase`; timestamps stay RFC 3339 strings, like scout's.
//
// Every enum decodes a value it doesn't know (a newer server) as `.unknown` instead of failing the
// whole response.

/// A PR's state, as `beagle recap list` shows it; its declaration order is the list's order.
nonisolated enum RecapState: String, Decodable, Sendable, CaseIterable {
  case draft, open, merged, closed, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// Where a comment thread lives on the PR.
nonisolated enum RecapThreadKind: String, Decodable, Sendable, CaseIterable {
  /// A review thread on a line of the diff.
  case inline
  /// A comment in the conversation tab.
  case conversation
  /// The body of a review (approve, request changes, comment).
  case review
  case unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// One recap's screen, by its id (`widgets-42`, also its folder name on the Mac).
nonisolated struct RecapRoute: Hashable, Sendable {
  let id: String

  /// The path of `GET /v1/recap/{id}`.
  var segments: [String] { ["v1", "recap", id] }
}

/// `GET /v1/recap`: the rows `beagle recap list --json` prints, plus any recap folders it
/// couldn't read.
nonisolated struct RecapList: Decodable, Equatable, Sendable {
  let recaps: [RecapRow]
  let warnings: [String]
}

/// One recap, as the list shows it.
nonisolated struct RecapRow: Decodable, Equatable, Sendable, Identifiable {
  let id: String
  /// `owner/name`.
  let repo: String
  let number: Int
  let title: String
  let state: RecapState
  /// `ABC-123`, when the title or the Mac named one.
  let ticket: String?
  /// When the PR was opened (RFC 3339).
  let created: String?
  /// The PR on GitHub.
  let url: String

  /// `owner/repo#42`.
  var label: String { "\(repo)#\(number)" }
  var route: RecapRoute { RecapRoute(id: id) }
}

/// `GET /v1/recap/{id}`: the manifest, the Markdown write-up and its diagrams.
nonisolated struct RecapDetail: Decodable, Equatable, Sendable {
  let id: String
  /// Whether it is on the archive shelf.
  let archived: Bool
  let manifest: RecapManifest
  /// The write-up (Markdown); empty before an agent has written it.
  let summary: String
  let diagrams: [RecapDiagram]
  /// Files in the recap's folder the Mac couldn't read.
  let warnings: [String]
}

/// The PR's facts, as `recap.toml` keeps them.
nonisolated struct RecapManifest: Decodable, Equatable, Sendable {
  /// `owner/name`.
  let repo: String
  let number: Int
  let title: String
  let url: String
  let state: RecapState
  let author: String?
  /// Head and base branch.
  let branch: String?
  let base: String?
  let ticket: String?
  let ticketUrl: String?
  let additions: Int
  let deletions: Int
  /// Files changed.
  let files: Int
  /// RFC 3339, from GitHub.
  let created: String?
  let updated: String?
  let mergedAt: String?

  /// `owner/repo#42`.
  var label: String { "\(repo)#\(number)" }
}

/// One ASCII diagram; `text` is the art with any colour codes removed (`ansi` is not read).
nonisolated struct RecapDiagram: Decodable, Equatable, Sendable, Identifiable {
  /// The file name without `.txt`, e.g. `01-retry-loop`.
  let name: String
  let text: String

  var id: String { name }
}

/// `GET /v1/recap/{id}/diff`: the unified diff, cut at 2 MB.
nonisolated struct RecapDiff: Decodable, Equatable, Sendable {
  let id: String
  let diff: String
  /// The diff was longer than the server sends.
  let truncated: Bool
}

/// `GET /v1/recap/{id}/comments`: the PR's threads as last synced on the Mac.
nonisolated struct RecapComments: Decodable, Equatable, Sendable {
  let id: String
  /// When the threads were last synced (RFC 3339); `nil` if never.
  let fetched: String?
  let threads: [RecapThread]
}

/// One thread: its first comment, then the replies, with your read state and the agent's review.
nonisolated struct RecapThread: Decodable, Equatable, Sendable, Identifiable {
  /// `t-<id>` (inline), `c-<id>` (conversation) or `r-<id>` (review).
  let id: String
  let kind: RecapThreadKind
  /// The file and line of an inline thread; `line` is `nil` once GitHub no longer knows it.
  let path: String?
  let line: Int?
  /// Resolved on GitHub (inline threads only).
  let resolved: Bool
  /// The code it was on has changed since (inline threads only).
  let outdated: Bool
  /// The review's state, e.g. `APPROVED`, for a `review` thread.
  let state: String?
  /// Where it lives, as the TUI says it: `src/hooks.rs:88`, `conversation`, `review · approved`.
  let place: String
  /// You have seen its newest comment.
  let read: Bool
  /// Oldest first.
  let comments: [RecapComment]
  /// The agent's review; `nil` until one is written.
  let review: RecapReview?
}

/// One comment in a thread.
nonisolated struct RecapComment: Decodable, Equatable, Sendable, Identifiable {
  /// GitHub's id.
  let id: String
  let author: String
  /// GitHub marks the author a bot.
  let bot: Bool
  /// From an ignored author: shown as context, never counted.
  let context: Bool
  /// RFC 3339.
  let created: String
  /// Markdown.
  let body: String
  /// The comment on GitHub.
  let url: String
}

/// The agent's local review of a thread.
nonisolated struct RecapReview: Decodable, Equatable, Sendable {
  /// The "In short" answer.
  let inShort: String
  /// The rest of the review (Markdown).
  let markdown: String
  /// `false` when people replied after the review was written.
  let current: Bool
}
