import BeagleAPI
import SwiftUI

/// Agent on the home screen: agentd's jobs as workflows, their runs, and each run's log.
enum AgentTool {
  static let tool = Tool(
    id: ToolIcon.agent.id, name: ToolIcon.agent.name,
    summary: "Scheduled and on-demand coding agents: jobs, runs and logs",
    systemImage: ToolIcon.agent.systemImage,
    screen: { api in AnyView(AgentRoot(api: api)) },
    routes: links)

  /// The screens an agent link opens past the job list.
  ///
  /// `runs` → every run, `runs/<id>` → that run, `runs/<id>/log` → the run, then its log. Any
  /// other agent link opens the job list.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.first == "runs" else { return [] }
    guard segments.count >= 2, !segments[1].isEmpty else { return [AllRunsRoute()] }
    let run = RunRoute(id: segments[1], title: segments[1])
    if segments.count == 3, segments[2] == "log" { return [run, RunLogRoute(id: segments[1])] }
    return [run]
  }
}

/// One job's runs.
nonisolated struct JobRoute: Hashable {
  let project: String
  let entry: String
}

/// Every run, newest first.
nonisolated struct AllRunsRoute: Hashable {}

/// One run; the title shows until it loads.
nonisolated struct RunRoute: Hashable {
  let id: String
  let title: String
}

/// One run's log.
nonisolated struct RunLogRoute: Hashable {
  let id: String
}

/// Agent's first screen.
///
/// It declares where the agent screens navigate, so the home screen needs no agent routes.
struct AgentRoot: View {
  let api: BeagleAPI

  var body: some View {
    JobListView(api: api)
      .navigationDestination(for: JobRoute.self) { route in
        JobRunsView(api: api, route: route)
      }
      .navigationDestination(for: AllRunsRoute.self) { _ in
        AllRunsView(api: api)
      }
      .navigationDestination(for: RunRoute.self) { route in
        RunDetailView(api: api, route: route)
      }
      .navigationDestination(for: RunLogRoute.self) { route in
        RunLogView(api: api, route: route)
      }
  }
}
