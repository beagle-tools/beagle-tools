import BeagleAPI
import BeagleUI
import SwiftUI

/// One run: its header and details, the workflow run it belongs to, its write-up, its latest
/// events and a link to its log — agenttop's run pane.
struct RunDetailView: View {
  let api: BeagleAPI
  let route: RunRoute
  @State private var remote = Remote<RunDetail>()

  var body: some View {
    RemoteContent(remote: remote, retry: load) { detail in
      List {
        RunHeader(detail: detail)
        if detail.chain.runs.count > 1 {
          Section {
            ChainView(chain: detail.chain, current: detail.run.id)
          } header: {
            Text("Workflow run")
          } footer: {
            let cost = detail.chain.costUsd
            Text(
              "Total \(AgentFormat.cost(cost.total))\(cost.partial ? " so far" : "") "
                + "across \(detail.chain.runs.count) step runs")
          }
        }
        RunFacts(detail: detail)
        if let writeup = detail.writeup {
          Section("Write-up · \(writeup.kind)") {
            MarkdownView(text: writeup.markdown)
            if writeup.truncated {
              Text("Cut short; the full write-up is on your Mac.")
                .font(.caption).foregroundStyle(.secondary)
            }
          }
        }
        Section("Recent events") {
          if detail.events.isEmpty {
            Text("Nothing recorded").foregroundStyle(.secondary)
          }
          ForEach(Array(detail.events.suffix(8).enumerated()), id: \.offset) { _, entry in
            LogEntryRow(entry: entry, lineLimit: 4)
          }
          NavigationLink(value: RunLogRoute(id: detail.run.id)) {
            Label("Log", systemImage: "text.alignleft")
          }
          .accessibilityIdentifier("run.log")
        }
      }
    }
    .navigationTitle(remote.value?.run.agent ?? route.title)
    .navigationBarTitleDisplayMode(.inline)
    .liveRefresh(remote.value?.chain.runs.contains { $0.state.isLive } ?? false, load)
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.agentRun(route.id) })
  }
}

/// State, project/agent and the line the run wrote for its notification.
private struct RunHeader: View {
  let detail: RunDetail

  var body: some View {
    Section {
      HStack {
        RunStateBadge(state: detail.run.state)
          .accessibilityIdentifier("run.state")
        Spacer()
        if detail.run.state == .running { Spinner().accessibilityLabel("running") }
      }
      Text("\(detail.run.project) / \(detail.run.agent)").font(.headline)
      if let headline = detail.headline {
        Text(headline)
      }
      Text(detail.run.id).font(.caption.monospaced()).foregroundStyle(.secondary)
        .textSelection(.enabled)
    }
  }
}

/// Trigger, model, cost, turns, timings, exit code, params.
private struct RunFacts: View {
  let detail: RunDetail
  private var run: AgentRun { detail.run }

  var body: some View {
    Section("Details") {
      LabeledContent("Trigger", value: trigger)
      LabeledContent("Model", value: run.model ?? "agent default")
      LabeledContent("Cost", value: run.costUsd.map(AgentFormat.cost) ?? "—")
      if detail.chain.runs.count > 1 {
        let cost = detail.chain.costUsd
        LabeledContent(
          "Workflow cost", value: AgentFormat.cost(cost.total) + (cost.partial ? " so far" : ""))
      }
      LabeledContent("Turns", value: run.numTurns.map(String.init) ?? "—")
      LabeledContent("Started", value: when(run.startedAt) ?? "not yet")
      LabeledContent("Finished", value: when(run.finishedAt) ?? "—")
      LabeledContent(
        run.state.isLive ? "Running for" : "Duration",
        value: run.elapsed().map(AgentFormat.duration) ?? "—")
      if let code = run.exitCode {
        LabeledContent("Exit code", value: String(code))
          .foregroundStyle(code == 0 ? Color.primary : Color.red)
      }
      if let params = run.params, !params.isEmpty {
        ForEach(params.keys.sorted(), id: \.self) { key in
          LabeledContent(key, value: params[key]?.text ?? "")
            .font(.callout.monospaced())
        }
      }
    }
  }

  private var trigger: String {
    if let parent = run.parentRunId {
      let agent = detail.chain.runs.first { $0.id == parent }?.agent
      return "started by \(agent ?? "an earlier run")"
    }
    return run.trigger == .cron ? "schedule" : "manual"
  }

  private func when(_ timestamp: String?) -> String? {
    Timestamp.date(timestamp)?.formatted(date: .abbreviated, time: .shortened)
  }
}

/// A run tree drawn like a job's steps: connector lines, state, step, duration.
///
/// Tapping another step run opens it.
struct ChainView: View {
  let chain: RunChain
  let current: String

  var body: some View {
    let prefixes = TreeLines.prefixes(chain.runs.map { $0.depth ?? 0 })
    ForEach(Array(chain.runs.enumerated()), id: \.element.id) { index, run in
      let row = ChainRow(run: run, prefix: prefixes[index], isCurrent: run.id == current)
      if run.id == current {
        row
      } else {
        NavigationLink(value: RunRoute(id: run.id, title: run.agent)) { row }
          .accessibilityIdentifier("chain.\(run.id)")
      }
    }
  }
}

private struct ChainRow: View {
  let run: AgentRun
  let prefix: String
  let isCurrent: Bool

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 4) {
      Text(prefix).font(.callout.monospaced()).foregroundStyle(.tertiary)
        .accessibilityHidden(true)
      RunGlyph(state: run.state).font(.callout)
      Text(run.agent).font(.callout).fontWeight(isCurrent ? .bold : .regular)
      if isCurrent {
        Text("this run").font(.caption2).foregroundStyle(.secondary)
      }
      Spacer(minLength: 4)
      if let seconds = run.elapsed() {
        Text(AgentFormat.duration(seconds)).font(.caption.monospacedDigit())
          .foregroundStyle(.secondary)
      }
    }
    .accessibilityElement(children: .combine)
  }
}
