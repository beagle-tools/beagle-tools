import BeagleAPI
import BeagleUI
import SwiftUI

/// Every sandbox run, newest start first, like the `beagle sandbox` TUI's list: status, plan,
/// attempt, round, spend and the last event.
///
/// A row pushes a ``SandboxRunRoute``; the screen it opens is declared by Sandbox's root view.
struct SandboxListView: View {
  let api: BeagleAPI
  @State private var remote = Remote<SandboxRuns>()

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      if list.runs.isEmpty {
        ContentUnavailableView(
          "No sandbox runs", systemImage: ToolIcon.sandbox.systemImage,
          description: Text("Start one on your Mac with `beagle sandbox run plan.md --detach`."))
      } else {
        List {
          let live = list.runs.filter(\.status.isLive)
          let ended = list.runs.filter { !$0.status.isLive }
          if !live.isEmpty {
            Section("Live") { rows(live) }
          }
          if !ended.isEmpty {
            Section("Ended") { rows(ended) }
          }
        }
        .accessibilityIdentifier("sandbox.list")
      }
    }
    .navigationTitle("Sandbox")
    .liveRefresh(remote.value?.runs.contains { $0.status.isLive } ?? false, load)
  }

  private func rows(_ runs: [SandboxRun]) -> some View {
    ForEach(runs) { run in
      NavigationLink(value: run.route) {
        SandboxRunRow(run: run)
      }
      .accessibilityIdentifier("sandbox.run.\(run.id)")
    }
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.sandboxRuns() })
  }
}

/// One run: status glyph, plan title, id, round, spend and the last event.
struct SandboxRunRow: View {
  let run: SandboxRun

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        SandboxGlyph(status: run.status)
        Text(run.title).font(.headline).lineLimit(2)
        Spacer()
        Text(run.status.label)
          .font(.caption.bold())
          .foregroundStyle(run.status.color)
      }
      HStack(spacing: 10) {
        Text(run.id).font(.caption.monospaced()).lineLimit(1)
        if run.attempt > 1 {
          Text("attempt \(run.attempt)").font(.caption)
        }
        Label(SandboxFormat.rounds(run), systemImage: "arrow.clockwise")
          .font(.caption)
        Text(SandboxFormat.spend(run)).font(.caption.monospacedDigit())
      }
      .foregroundStyle(.secondary)
      if !run.lastEvent.isEmpty {
        Text(run.lastEvent)
          .font(.footnote)
          .foregroundStyle(.secondary)
          .lineLimit(2)
      }
    }
    .padding(.vertical, 2)
  }
}

#if DEBUG
  #Preview {
    NavigationStack {
      List {
        SandboxRunRow(
          run: SandboxRun(
            id: "fix-retry-3f9a", title: "Fix the retry loop", status: .running, live: true,
            attempt: 1, round: 3, maxRounds: 10, costUsd: 1.25, maxUsd: 5, started: nil,
            updated: nil, runtimeSecs: 1800, lastEvent: "round 3 of 10 started", stopReason: nil,
            detail: nil))
      }
    }
  }
#endif
