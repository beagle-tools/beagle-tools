import Foundation

/// `GET /v1/features`: which beagle tools are turned on on the Mac (docs/serve-api.md, Features).
///
/// The Mac's `features.toml` is the only truth; the phone shows this list and asks the Mac to
/// change it.
public struct FeatureList: Codable, Equatable, Sendable {
  /// One tool and whether it is on.
  public struct Feature: Codable, Equatable, Sendable, Identifiable {
    /// The route prefix and push tool, e.g. `rca`.
    public let id: String
    /// The name to show, e.g. `RCA`.
    public let name: String
    /// It is turned on.
    public let on: Bool
    /// Always on (`serve`, `server-mode`): no switch.
    public let core: Bool
    /// Hard needs: it can't be on while these are off.
    public let needs: [String]
    /// Soft needs: some of its parts use these.
    public let uses: [String]
    /// The tools that hard-need it.
    public let neededBy: [String]
    /// One line on what it is.
    public let summary: String

    /// A feature (for tests, previews and the demo server).
    public init(
      id: String, name: String, on: Bool, core: Bool = false, needs: [String] = [],
      uses: [String] = [], neededBy: [String] = [], summary: String = ""
    ) {
      self.id = id
      self.name = name
      self.on = on
      self.core = core
      self.needs = needs
      self.uses = uses
      self.neededBy = neededBy
      self.summary = summary
    }
  }

  /// Every tool the Mac knows, switchable ones first.
  public let features: [Feature]
  /// What is wrong with `features.toml`, as sentences to show.
  public let problems: [String]

  /// A list (for tests, previews and the demo server).
  public init(features: [Feature], problems: [String] = []) {
    self.features = features
    self.problems = problems
  }

  /// What an older Mac without feature switches means: every tool is on.
  public static let allOn = FeatureList(features: [])

  /// Whether `id` is on; a tool the Mac doesn't list is on.
  public func isOn(_ id: String) -> Bool {
    features.first { $0.id == id }?.on ?? true
  }

  /// The tools with a switch.
  public var switchable: [Feature] { features.filter { !$0.core } }

  /// The tools that are always on.
  public var core: [Feature] { features.filter(\.core) }
}

/// The answer to `PUT /v1/features/{tool}`: the list as it now stands (or would, for a dry run),
/// and the steps the switch took.
public struct FeatureChange: Decodable, Equatable, Sendable {
  /// One step, or a note.
  public struct Action: Decodable, Equatable, Sendable {
    /// What it did, e.g. `beagle rca agent uninstall (com.beagle.agentd)`; `note` for a note.
    public let what: String
    /// It worked; a failed step still leaves the tool switched.
    public let ok: Bool
    /// What happened, or the note's sentence.
    public let message: String

    /// A step (for tests and the demo server).
    public init(what: String, ok: Bool = true, message: String) {
      self.what = what
      self.ok = ok
      self.message = message
    }

    /// A sentence to show as is (`also turning on scout (crew needs it)`), not a step.
    public var isNote: Bool { what == "note" }
  }

  /// Every tool, as it now stands.
  public let features: [FeatureList.Feature]
  /// What is wrong with `features.toml`.
  public let problems: [String]
  /// Nothing changed: this is what would happen.
  public let dryRun: Bool
  /// Notes first, then each background step, then `<tool> on|off`.
  public let actions: [Action]

  /// The list this answer leaves.
  public var list: FeatureList { FeatureList(features: features, problems: problems) }

  /// The notes' sentences.
  public var notes: [String] { actions.filter(\.isNote).map(\.message) }

  /// The background steps, without notes and without the final `<tool> on|off` lines.
  public var steps: [Action] {
    let switched = Set(features.flatMap { ["\($0.id) on", "\($0.id) off"] })
    return actions.filter { !$0.isNote && !switched.contains($0.what) }
  }

  /// The steps that failed.
  public var failed: [Action] { actions.filter { !$0.ok } }
}

extension BeagleAPI {
  /// How long a switch may take: each step on the Mac is capped at 2 minutes, the whole call at 10.
  public static let switchTimeout: TimeInterval = 600

  /// `GET /v1/features`; an older Mac that answers `404 not_found` has every tool on.
  public func features() async throws -> FeatureList {
    do {
      return try await get(["v1", "features"])
    } catch APIError.server(404, let code, _) where code != "feature_off" {
      return .allOn
    }
  }

  /// `PUT /v1/features/{id}`: turns a tool on or off; `dryRun` only says what would happen,
  /// `force` turns it off though work is live (`409 feature_busy` without it).
  ///
  /// A refusal is `APIError.server(409, code, message)`, `code` one of `feature_core`,
  /// `feature_needed` or `feature_busy`; show its message as it came.
  public func setFeature(
    _ id: String, on: Bool, dryRun: Bool = false, force: Bool = false
  ) async throws -> FeatureChange {
    var body: [String: Bool] = ["on": on]
    if dryRun { body["dry_run"] = true }
    if force { body["force"] = true }
    let data = try JSONEncoder().encode(body)
    return try await send(
      "PUT", ["v1", "features", id], body: data, timeout: Self.switchTimeout)
  }
}
