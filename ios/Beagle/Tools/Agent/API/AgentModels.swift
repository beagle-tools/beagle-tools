import BeagleAPI
import Foundation

// The agent JSON `beagle serve` answers (docs/serve-api.md, "Agent"): agentd's
// jobs, runs and logs. Keys arrive in snake_case and are decoded with
// `.convertFromSnakeCase`. Timestamps stay RFC 3339 strings; `Timestamp`
// turns them into dates for display.

/// A run's state.
///
/// Unknown values (a newer server) decode as `.unknown` instead of failing the whole response.
nonisolated enum RunState: String, Decodable, Sendable, CaseIterable {
  case pending, running, succeeded, failed, timedout, killed, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }

  /// Pending or running: the run may still change.
  var isLive: Bool { self == .pending || self == .running }
}

/// What started a run: its schedule, or a person or another run (`manual`).
nonisolated enum RunTrigger: String, Decodable, Sendable {
  case cron, manual, unknown

  init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

/// The run object every agent answer uses.
///
/// `depth` is set only in a run detail's `chain`; `live`, `params` and `workdir` only on a run
/// detail's own `run`.
nonisolated struct AgentRun: Decodable, Equatable, Sendable, Identifiable {
  let id: String
  let project: String
  let agent: String
  let state: RunState
  let trigger: RunTrigger
  let parentRunId: String?
  let model: String?
  let costUsd: Double?
  let numTurns: Int?
  let exitCode: Int?
  let createdAt: String
  let startedAt: String?
  let finishedAt: String?
  let durationSeconds: Int?
  var depth: Int?
  var live: Bool?
  var params: [String: ParamValue]?
  var workdir: String?

  /// Seconds it ran: the server's count once finished, else counted from its start up to `now`.
  func elapsed(now: Date = .now) -> Int? {
    if let durationSeconds { return durationSeconds }
    guard state.isLive, let start = Timestamp.date(startedAt ?? createdAt) else { return nil }
    return max(0, Int(now.timeIntervalSince(start)))
  }
}

/// A run param's value, shown as text whatever JSON type it arrived as.
nonisolated struct ParamValue: Decodable, Equatable, Sendable {
  let text: String

  init(text: String) { self.text = text }

  init(from decoder: Decoder) throws {
    let value = try decoder.singleValueContainer()
    if let text = try? value.decode(String.self) {
      self.text = text
    } else if let bool = try? value.decode(Bool.self) {
      self.text = String(bool)
    } else if let int = try? value.decode(Int.self) {
      self.text = String(int)
    } else if let number = try? value.decode(Double.self) {
      self.text = String(number)
    } else {
      self.text = value.decodeNil() ? "null" : "…"
    }
  }
}

/// Whether agentd is ticking, from its heartbeat file.
nonisolated struct Daemon: Decodable, Equatable, Sendable {
  nonisolated enum State: String, Decodable, Sendable {
    case running, stalled, stopped, unknown

    init(from decoder: Decoder) throws {
      let raw = try decoder.singleValueContainer().decode(String.self)
      self = Self(rawValue: raw) ?? .unknown
    }
  }

  let state: State
  let running: Bool
  let lastHeartbeat: String?
  let heartbeatAgeSeconds: Int?
  let tickSeconds: Int?
  /// agenttop's banner; shown whenever it isn't nil.
  let message: String?
}

/// One `from → to` edge of a job's DAG.
nonisolated struct JobEdge: Decodable, Equatable, Sendable {
  let from: String
  let to: String
}

/// One row of a job's tree, as agenttop prints it.
nonisolated struct JobTreeRow: Decodable, Equatable, Sendable {
  let agent: String
  let depth: Int
}

/// A job: an entry agent and the steps it fans out to.
nonisolated struct AgentJob: Decodable, Equatable, Sendable, Identifiable {
  let key: String
  let project: String
  let entry: String
  let schedule: String?
  let enabled: Bool
  let running: Bool
  let activeSteps: [String]
  let activeRunIds: [String]
  let lastRun: AgentRun?
  let steps: [String]
  let edges: [JobEdge]
  let tree: [JobTreeRow]

  var id: String { key }
}

/// An agent agentd has loaded (a job's entry or one of its steps).
nonisolated struct AgentSpec: Decodable, Equatable, Sendable, Identifiable {
  let project: String
  let name: String
  let runner: String
  let model: String?
  let schedule: String?
  let timezone: String
  let enabled: Bool
  let entrypoint: Bool
  let triggers: [String]
  let timeoutMinutes: Int?
  let maxConcurrent: Int?
  let running: Int
  let pending: Int
  let lastRun: AgentRun?

  var id: String { "\(project)/\(name)" }
}

/// `GET /v1/agent`.
nonisolated struct AgentOverview: Decodable, Equatable, Sendable {
  let daemon: Daemon
  let jobs: [AgentJob]
  let agents: [AgentSpec]

  /// The agent `name` of `project`.
  func agent(_ project: String, _ name: String) -> AgentSpec? {
    agents.first { $0.project == project && $0.name == name }
  }

  /// Agents no job lists as its entry or a step.
  var looseAgents: [AgentSpec] {
    let inJobs = Set(jobs.flatMap { job in job.steps.map { "\(job.project)/\($0)" } })
    return agents.filter { !inJobs.contains($0.id) }
  }
}

/// `GET /v1/agent/runs`.
nonisolated struct RunList: Decodable, Equatable, Sendable {
  let runs: [AgentRun]
}

/// The write-up agenttop's `w` opens for a step, raw Markdown.
nonisolated struct Writeup: Decodable, Equatable, Sendable {
  /// `investigation`, `step`, `run` or `chain`: where it came from.
  let kind: String
  let markdown: String
  let truncated: Bool
}

/// The run tree a run belongs to.
nonisolated struct RunChain: Decodable, Equatable, Sendable {
  nonisolated struct Cost: Decodable, Equatable, Sendable {
    let total: Double
    /// Some run hasn't reported a cost yet, so `total` is a floor.
    let partial: Bool
  }

  let rootRunId: String
  let costUsd: Cost
  /// Depth-first from the root (`depth` 0), children oldest first.
  let runs: [AgentRun]
}

/// One entry of a run's feed.
nonisolated struct LogEntry: Decodable, Equatable, Sendable {
  let ts: String?
  /// Open-ended: unknown tags show as plain text.
  let tag: String
  let source: String?
  let body: String
}

/// `GET /v1/agent/runs/{id}`.
nonisolated struct RunDetail: Decodable, Equatable, Sendable {
  let run: AgentRun
  let headline: String?
  let writeup: Writeup?
  let children: [AgentRun]
  let chain: RunChain
  let events: [LogEntry]
}

/// `GET /v1/agent/runs/{id}/log`.
nonisolated struct RunLog: Decodable, Equatable, Sendable {
  let runId: String
  let state: RunState
  let live: Bool
  /// The log file is gone (retention); the feed keeps only how the run ended.
  let pruned: Bool
  let truncated: Bool
  let entries: [LogEntry]
}
