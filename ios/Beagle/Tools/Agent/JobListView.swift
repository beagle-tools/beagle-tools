import BeagleAPI
import BeagleUI
import SwiftUI

/// agentd's jobs, grouped by project, each drawn as its workflow, like agenttop's jobs pane.
struct JobListView: View {
  let api: BeagleAPI
  @State private var remote = Remote<AgentOverview>()
  @State private var runningOnly = false

  var body: some View {
    RemoteContent(remote: remote, retry: load) { overview in
      List {
        if let message = overview.daemon.message {
          DaemonBanner(state: overview.daemon.state, message: message)
        }
        let jobs = overview.jobs.filter { !runningOnly || $0.running }
        if overview.jobs.isEmpty {
          ContentUnavailableView(
            "No jobs yet", systemImage: "cpu",
            description: Text("Add an agent manifest on your Mac and run `beagle agent apply`."))
        } else if jobs.isEmpty {
          ContentUnavailableView(
            "Nothing running", systemImage: "pause.circle",
            description: Text("Turn off Running only to see every job."))
        }
        ForEach(projects(jobs), id: \.self) { project in
          Section(project) {
            ForEach(jobs.filter { $0.project == project }) { job in
              NavigationLink(value: JobRoute(project: job.project, entry: job.entry)) {
                JobCard(job: job, steps: job.workflow(in: overview))
              }
              .accessibilityIdentifier("job.\(job.key)")
            }
          }
        }
        if !runningOnly && !overview.looseAgents.isEmpty {
          Section("Other agents") {
            ForEach(overview.looseAgents) { agent in
              HStack {
                RunGlyph(state: agent.lastRun?.state, spinning: agent.running > 0)
                Text("\(agent.project)/\(agent.name)")
                Spacer()
                if let when = ago(agent.lastRun?.createdAt) {
                  Text(when).font(.caption).foregroundStyle(.secondary)
                }
              }
            }
          }
        }
      }
      .accessibilityIdentifier("agent.jobs")
    }
    .navigationTitle("Agent")
    .toolbar {
      ToolbarItemGroup(placement: .topBarTrailing) {
        Toggle(isOn: $runningOnly) {
          Label("Running only", systemImage: "play.circle")
        }
        .toggleStyle(.button)
        .accessibilityIdentifier("agent.runningOnly")
        NavigationLink(value: AllRunsRoute()) {
          Label("All runs", systemImage: "list.bullet.rectangle")
        }
        .accessibilityIdentifier("agent.allRuns")
      }
    }
    .liveRefresh(remote.value?.jobs.contains { $0.running } ?? false, watching: runningOnly, load)
  }

  /// Projects in the order their newest job appears.
  private func projects(_ jobs: [AgentJob]) -> [String] {
    var seen: [String] = []
    for job in jobs where !seen.contains(job.project) { seen.append(job.project) }
    return seen
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.agentOverview() })
  }
}

/// agenttop's banner when agentd isn't ticking: nothing scheduled starts.
struct DaemonBanner: View {
  let state: Daemon.State
  let message: String

  var body: some View {
    Label {
      VStack(alignment: .leading, spacing: 2) {
        Text(state == .stalled ? "agentd is stalled" : "agentd is not running").bold()
        Text(message).font(.footnote)
      }
    } icon: {
      Image(systemName: "exclamationmark.octagon.fill")
    }
    .foregroundStyle(.white)
    .listRowBackground(Color.red)
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("agent.daemon")
  }
}

/// A job: its entry, schedule and last run, then its steps as a tree.
struct JobCard: View {
  let job: AgentJob
  let steps: [WorkflowStep]

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(alignment: .firstTextBaseline) {
        Text(job.entry).font(.headline)
        if !job.enabled {
          Text("disabled").font(.caption.bold()).foregroundStyle(.secondary)
        }
        Spacer()
        if job.running {
          Text("running").font(.caption.bold()).foregroundStyle(Color.working)
        }
      }
      HStack(spacing: 6) {
        Label(AgentFormat.schedule(job.schedule), systemImage: "calendar")
        if let when = ago(job.lastRun?.createdAt) {
          Text("·")
          Text("last run \(when)")
        }
      }
      .font(.caption)
      .foregroundStyle(.secondary)
      WorkflowStepsView(steps: steps)
    }
    .padding(.vertical, 4)
  }
}

/// A job's steps in tree order: connector lines, the state symbol and the step's name.
struct WorkflowStepsView: View {
  let steps: [WorkflowStep]

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      ForEach(steps) { step in
        HStack(alignment: .firstTextBaseline, spacing: 4) {
          Text(step.prefix)
            .font(.callout.monospaced())
            .foregroundStyle(.tertiary)
            .accessibilityHidden(true)
          RunGlyph(state: step.lastRun?.state, spinning: step.running)
            .font(.callout)
          Text(step.agent)
            .font(.callout)
            .fontWeight(step.running ? .semibold : .regular)
            .foregroundStyle(step.repeated ? .secondary : .primary)
          Spacer(minLength: 4)
          if let when = ago(step.lastRun?.createdAt), !step.repeated {
            Text(when).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
          }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("step.\(step.agent)")
      }
    }
  }
}
