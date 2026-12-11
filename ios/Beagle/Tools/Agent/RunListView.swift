import BeagleAPI
import BeagleUI
import SwiftUI

/// One job: its workflow, then its runs newest first, each with the step runs it fanned out to.
struct JobRunsView: View {
  let api: BeagleAPI
  let route: JobRoute
  @State private var overview = Remote<AgentOverview>()
  @State private var runs = Remote<RunList>()

  var body: some View {
    RemoteContent(remote: runs, retry: load) { list in
      let workflowRuns = WorkflowRun.group(
        list.runs.filter { $0.project == route.project }, entry: route.entry)
      List {
        if let value = overview.value,
          let job = value.jobs.first(where: {
            $0.project == route.project && $0.entry == route.entry
          })
        {
          Section("Workflow") {
            JobCard(job: job, steps: job.workflow(in: value))
          }
        }
        Section("Runs") {
          if workflowRuns.isEmpty {
            Text("No runs yet").foregroundStyle(.secondary)
          }
          ForEach(workflowRuns) { run in
            NavigationLink(value: RunRoute(id: run.root.id, title: run.root.agent)) {
              WorkflowRunRow(run: run)
            }
            .accessibilityIdentifier("run.\(run.root.id)")
          }
        }
      }
    }
    .navigationTitle(route.entry)
    .navigationBarTitleDisplayMode(.inline)
    .liveRefresh(runs.value?.runs.contains { $0.state.isLive } ?? false, load)
  }

  private func load() async {
    overview.apply(await Remote.fetch { try await api.agentOverview() })
    runs.apply(await Remote.fetch { try await api.agentRuns(project: route.project, limit: 200) })
  }
}

/// A job run: its overall state, when and how it started, and each step run's state in order.
struct WorkflowRunRow: View {
  let run: WorkflowRun

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        RunGlyph(state: run.state)
        Text(ago(run.root.createdAt) ?? run.root.createdAt).font(.headline)
        Spacer()
        Text(run.root.trigger == .cron ? "scheduled" : "manual")
          .font(.caption).foregroundStyle(.secondary)
      }
      steps
        .font(.caption)
        .accessibilityLabel(
          run.runs.map { "\($0.agent) \($0.state.label)" }.joined(separator: ", "))
      HStack(spacing: 10) {
        if let seconds = elapsed {
          Label(AgentFormat.duration(seconds), systemImage: "timer")
        }
        let cost = run.cost
        if cost.total > 0 {
          Label(AgentFormat.cost(cost.total) + (cost.partial ? "+" : ""), systemImage: "dollarsign")
        }
      }
      .font(.caption)
      .foregroundStyle(.secondary)
    }
    .padding(.vertical, 2)
  }

  /// "ticket ✓ › context ✓ › implement …": every step run in tree order, coloured by state.
  private var steps: Text {
    run.runs.enumerated().reduce(Text("")) { text, item in
      let (index, step) = item
      let glyph = Text(Image(systemName: step.state.symbol)).foregroundStyle(step.state.color)
      let separator = index == 0 ? Text("") : Text("  ›  ").foregroundStyle(.tertiary)
      return Text("\(text)\(separator)\(glyph) \(step.agent)")
    }
  }

  /// From the first step's start to the last step's end, or to now while live.
  private var elapsed: Int? {
    guard let start = Timestamp.date(run.root.startedAt ?? run.root.createdAt) else { return nil }
    let ends = run.runs.compactMap { Timestamp.date($0.finishedAt) }
    let end = run.state.isLive ? Date.now : (ends.max() ?? start)
    return max(0, Int(end.timeIntervalSince(start)))
  }
}

/// Every run of every job, newest first.
struct AllRunsView: View {
  let api: BeagleAPI
  @State private var remote = Remote<RunList>()
  @State private var runningOnly = false

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      let runs = list.runs.filter { !runningOnly || $0.state.isLive }
      List {
        if runs.isEmpty {
          Text(runningOnly ? "Nothing running" : "No runs yet").foregroundStyle(.secondary)
        }
        ForEach(runs) { run in
          NavigationLink(value: RunRoute(id: run.id, title: run.agent)) {
            RunRow(run: run)
          }
          .accessibilityIdentifier("run.\(run.id)")
        }
      }
      .accessibilityIdentifier("agent.runs")
    }
    .navigationTitle("All runs")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      Toggle(isOn: $runningOnly) {
        Label("Running only", systemImage: "play.circle")
      }
      .toggleStyle(.button)
    }
    .liveRefresh(
      remote.value?.runs.contains { $0.state.isLive } ?? false, watching: runningOnly, load)
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.agentRuns(limit: 100) })
  }
}

/// One run: state, project/agent, when, and how long and how much.
struct RunRow: View {
  let run: AgentRun

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      RunGlyph(state: run.state)
      VStack(alignment: .leading, spacing: 2) {
        HStack(spacing: 4) {
          Text(run.agent).font(.headline)
          Text(run.project).font(.caption).foregroundStyle(.secondary)
        }
        HStack(spacing: 8) {
          if let when = ago(run.createdAt) { Text(when) }
          if run.parentRunId != nil {
            Text("step").foregroundStyle(.tertiary)
          } else if run.trigger == .cron {
            Text("scheduled").foregroundStyle(.tertiary)
          }
        }
        .font(.caption)
        .foregroundStyle(.secondary)
      }
      Spacer()
      VStack(alignment: .trailing, spacing: 2) {
        if let seconds = run.elapsed() {
          Text(AgentFormat.duration(seconds)).font(.caption.monospacedDigit())
        }
        if let cost = run.costUsd {
          Text(AgentFormat.cost(cost)).font(.caption.monospacedDigit())
            .foregroundStyle(.secondary)
        }
      }
    }
  }
}
