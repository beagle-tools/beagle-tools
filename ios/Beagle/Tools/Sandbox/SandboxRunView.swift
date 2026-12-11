import BeagleAPI
import BeagleUI
import SwiftUI

/// One sandbox run, like the `beagle sandbox` TUI's detail: its status, the checkpoint, the PR
/// stack (each opens on GitHub) and the proxy's recent traffic.
///
/// Read-only: stopping, resuming and blocking a host stay on the Mac.
struct SandboxRunView: View {
  let api: BeagleAPI
  let route: SandboxRunRoute
  @State private var remote = Remote<SandboxRunDetail>()
  /// The server answered 404: no run folder with this id.
  @State private var missing = false

  var body: some View {
    Group {
      if missing && remote.value == nil {
        ContentUnavailableView {
          Label("No such run", systemImage: ToolIcon.sandbox.systemImage)
        } description: {
          Text("Your Mac has no sandbox run \(route.id). `beagle sandbox ls` lists them.")
        } actions: {
          Button("Try again") { Task { await load() } }
        }
        .accessibilityIdentifier("sandbox.missing")
      } else {
        RemoteContent(remote: remote, retry: load) { detail in
          List {
            SandboxStatusSection(
              run: detail.run, scoutProject: detail.scoutProject, scoutTask: detail.scoutTask)
            SandboxCheckpointSection(detail: detail)
            SandboxPRSection(prs: detail.prs, planned: detail.prsPlanned)
            SandboxTrafficSection(rows: detail.traffic)
          }
          .accessibilityIdentifier("sandbox.run")
        }
      }
    }
    .navigationTitle(remote.value?.run.title ?? route.title)
    .navigationBarTitleDisplayMode(.inline)
    .liveRefresh(remote.value?.run.status.isLive ?? false, load)
  }

  private func load() async {
    let result = await Remote.fetch { try await api.sandboxRun(route.id) }
    switch result {
    case .failure(let error): missing = TandemPRView.isMissing(error)
    case .success: missing = false
    case nil: break
    }
    remote.apply(result)
  }
}

/// The badge, why it stopped, and the run's numbers; a link to its scout project, or to the lead's
/// task when the run reports into one.
private struct SandboxStatusSection: View {
  let run: SandboxRun
  let scoutProject: String?
  let scoutTask: String?

  var body: some View {
    Section("Status") {
      VStack(alignment: .leading, spacing: 6) {
        SandboxStatusBadge(status: run.status)
          .accessibilityIdentifier("sandbox.status")
        Text(run.title).font(.headline)
        Text(run.id).font(.caption.monospaced()).foregroundStyle(.secondary)
          .textSelection(.enabled)
      }
      if let reason = run.stopReason {
        VStack(alignment: .leading, spacing: 2) {
          Text(SandboxFormat.reason(reason).capitalizedFirst).font(.subheadline.bold())
          if let detail = run.detail {
            Text(detail).font(.footnote).foregroundStyle(.secondary)
          }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("sandbox.stopReason")
      }
      LabeledContent("Attempt", value: String(run.attempt))
      LabeledContent("Round", value: SandboxFormat.rounds(run))
      LabeledContent("Spend", value: SandboxFormat.spend(run))
      LabeledContent(
        run.status.isLive ? "Running for" : "Ran for",
        value: AgentFormat.duration(run.runtimeSecs))
      LabeledContent("Started", value: ago(run.started) ?? "—")
      if !run.lastEvent.isEmpty {
        VStack(alignment: .leading, spacing: 2) {
          Text("Last event").font(.caption).foregroundStyle(.secondary)
          Text(run.lastEvent).font(.callout.monospaced())
        }
        .accessibilityElement(children: .combine)
      }
      if let scoutProject, let scoutTask {
        NavigationLink(value: TaskRoute(project: scoutProject, task: scoutTask, title: scoutTask)) {
          Label("Progress in the lead's task", systemImage: ToolIcon.scout.systemImage)
        }
        .accessibilityIdentifier("sandbox.scout")
      } else if let scoutProject {
        NavigationLink(value: ProjectRoute(id: scoutProject, title: run.title)) {
          Label("Progress in Scout", systemImage: ToolIcon.scout.systemImage)
        }
        .accessibilityIdentifier("sandbox.scout")
      }
    }
  }
}

/// The checkpoint the run left at its last stop, as Markdown.
private struct SandboxCheckpointSection: View {
  let detail: SandboxRunDetail

  var body: some View {
    Section("Checkpoint") {
      if let body = detail.checkpointBody {
        MarkdownView(text: body)
          .accessibilityIdentifier("sandbox.checkpoint")
      } else {
        Text("None yet: the run writes one when it stops.")
          .foregroundStyle(.secondary)
      }
    }
  }
}

/// The PR stack in order; an opened PR opens on GitHub.
private struct SandboxPRSection: View {
  let prs: [SandboxPR]
  let planned: Bool

  var body: some View {
    Section {
      if prs.isEmpty {
        Text("No PRs planned.").foregroundStyle(.secondary)
      }
      ForEach(prs) { pr in
        if let url = pr.url.flatMap(URL.init(string:)) {
          Link(destination: url) { SandboxPRRow(pr: pr) }
            .accessibilityIdentifier("sandbox.pr.\(pr.name)")
        } else {
          SandboxPRRow(pr: pr)
            .accessibilityIdentifier("sandbox.pr.\(pr.name)")
        }
      }
    } header: {
      Text("PRs")
    } footer: {
      if planned && !prs.isEmpty {
        Text("Planned: none is opened yet.")
      }
    }
  }
}

private struct SandboxPRRow: View {
  let pr: SandboxPR

  var body: some View {
    HStack(alignment: .firstTextBaseline) {
      VStack(alignment: .leading, spacing: 2) {
        Text(pr.title).font(.subheadline)
        Text(pr.number.map { "#\($0) · \(pr.name)" } ?? pr.name)
          .font(.caption.monospaced())
          .foregroundStyle(.secondary)
      }
      Spacer()
      if pr.url != nil {
        Image(systemName: "arrow.up.right.square").foregroundStyle(Color.accentColor)
      }
    }
    .foregroundStyle(.primary)
  }
}

/// The proxy's recent rows, newest first; denied ones in red.
private struct SandboxTrafficSection: View {
  let rows: [SandboxTraffic]

  var body: some View {
    Section {
      if rows.isEmpty {
        Text("No traffic yet.").foregroundStyle(.secondary)
      }
      ForEach(Array(rows.reversed().enumerated()), id: \.offset) { _, row in
        HStack(alignment: .firstTextBaseline) {
          Image(systemName: row.allowed ? "checkmark.circle" : "nosign")
            .foregroundStyle(row.allowed ? Color.green : Color.red)
            .accessibilityLabel(row.allowed ? "allowed" : "denied")
          VStack(alignment: .leading, spacing: 2) {
            Text(SandboxFormat.target(row))
              .font(.callout.monospaced())
              .foregroundStyle(row.allowed ? Color.primary : Color.red)
              .lineLimit(1)
            Text(
              "\(row.method) · \(row.status) · ↑\(SandboxFormat.bytes(row.sent)) "
                + "↓\(SandboxFormat.bytes(row.received))"
            )
            .font(.caption.monospaced())
            .foregroundStyle(.secondary)
          }
          Spacer()
          if let when = ago(row.time) {
            Text(when).font(.caption2).foregroundStyle(.secondary)
          }
        }
        .accessibilityElement(children: .combine)
      }
    } header: {
      Text("Recent traffic")
    } footer: {
      let denied = rows.filter { !$0.allowed }.count
      if !rows.isEmpty {
        Text("Last \(rows.count) requests · \(rows.count - denied) allowed · \(denied) denied")
          .accessibilityIdentifier("sandbox.traffic.summary")
      }
    }
  }
}

extension String {
  /// The string with its first letter upper-cased.
  fileprivate var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
