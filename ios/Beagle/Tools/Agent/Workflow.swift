import Foundation

// The pure shapes the agent screens draw: a job's steps as a tree, a job's
// runs grouped into workflow runs, and the text helpers. Nonisolated so unit
// tests call them synchronously.

/// The `├─` / `└─` / `│` lines in front of rows given depth-first with their depths, like
/// agenttop's tree.
nonisolated enum TreeLines {
  static func prefixes(_ depths: [Int]) -> [String] {
    depths.indices.map { row in
      let depth = depths[row]
      guard depth > 0 else { return "" }
      // A level continues below this row when the next row at or above that level is at it.
      func continues(_ level: Int) -> Bool {
        depths[(row + 1)...].first { $0 <= level } == level
      }
      let rails = (1..<depth).map { continues($0) ? "│  " : "   " }.joined()
      return rails + (continues(depth) ? "├─ " : "└─ ")
    }
  }
}

/// One step of a job as its card draws it.
nonisolated struct WorkflowStep: Identifiable, Equatable {
  /// The row in the job's tree.
  let id: Int
  let agent: String
  let depth: Int
  let prefix: String
  /// The step agent's newest run, any job's.
  let lastRun: AgentRun?
  /// A run of this job is on this step now.
  let running: Bool
  /// The step already appears above (a DAG step reachable two ways).
  let repeated: Bool
}

extension AgentJob {
  /// The job's steps in tree order, with each step's latest state.
  nonisolated func workflow(in overview: AgentOverview) -> [WorkflowStep] {
    let rows = tree.isEmpty ? [JobTreeRow(agent: entry, depth: 0)] : tree
    let prefixes = TreeLines.prefixes(rows.map(\.depth))
    var seen: Set<String> = []
    return rows.enumerated().map { index, row in
      defer { seen.insert(row.agent) }
      return WorkflowStep(
        id: index, agent: row.agent, depth: row.depth, prefix: prefixes[index],
        lastRun: overview.agent(project, row.agent)?.lastRun,
        running: activeSteps.contains(row.agent), repeated: seen.contains(row.agent))
    }
  }
}

/// One run of a job: the entry's run and every step run below it, depth-first.
nonisolated struct WorkflowRun: Identifiable, Equatable {
  let root: AgentRun
  /// The root first (`depth` 0), then its step runs, children oldest first.
  let runs: [AgentRun]

  var id: String { root.id }

  /// Live while any step is; else the first step that didn't succeed; else succeeded.
  var state: RunState {
    if runs.contains(where: { $0.state.isLive }) { return .running }
    return runs.first { $0.state != .succeeded }?.state ?? .succeeded
  }

  /// The summed reported cost, and whether some run hasn't reported one.
  var cost: (total: Double, partial: Bool) {
    (runs.compactMap(\.costUsd).reduce(0, +), runs.contains { $0.costUsd == nil })
  }

  /// The job's runs from a run list: one per run of `entry`, newest first, with the step runs
  /// the list holds hung below it by `parent_run_id`.
  static func group(_ list: [AgentRun], entry: String) -> [WorkflowRun] {
    let byParent = Dictionary(grouping: list.filter { $0.parentRunId != nil }) {
      $0.parentRunId ?? ""
    }
    func walk(_ run: AgentRun, depth: Int, into out: inout [AgentRun]) {
      guard out.count < 200, !out.contains(where: { $0.id == run.id }) else { return }
      var row = run
      row.depth = depth
      out.append(row)
      let kids = (byParent[run.id] ?? []).sorted { $0.createdAt < $1.createdAt }
      for kid in kids { walk(kid, depth: depth + 1, into: &out) }
    }
    return list.filter { $0.agent == entry }
      .sorted { $0.createdAt > $1.createdAt }
      .map { root in
        var runs: [AgentRun] = []
        walk(root, depth: 0, into: &runs)
        return WorkflowRun(root: root, runs: runs)
      }
  }
}

/// Durations, costs and schedules as the agent screens print them.
nonisolated enum AgentFormat {
  /// "42s", "5m 35s", "2h 05m".
  static func duration(_ seconds: Int) -> String {
    switch seconds {
    case ..<60: "\(seconds)s"
    case ..<3600: "\(seconds / 60)m \(String(format: "%02d", seconds % 60))s"
    default: "\(seconds / 3600)h \(String(format: "%02d", seconds % 3600 / 60))m"
    }
  }

  /// "$0.42"; "$0.004" under a cent.
  static func cost(_ usd: Double) -> String {
    usd > 0 && usd < 0.01 ? String(format: "$%.3f", usd) : String(format: "$%.2f", usd)
  }

  /// "cron 0 3 * * *", or "on demand" without a schedule.
  static func schedule(_ schedule: String?) -> String {
    guard let schedule, !schedule.isEmpty else { return "on demand" }
    return "cron \(schedule)"
  }
}
