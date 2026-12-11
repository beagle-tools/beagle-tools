import BeagleAPI
import BeagleUI
import SwiftUI

/// The end of a run's feed, oldest first and scrolled to the newest, as agenttop's log view
/// shows it; refreshed every few seconds while the run is live.
struct RunLogView: View {
  let api: BeagleAPI
  let route: RunLogRoute
  @State private var remote = Remote<RunLog>()

  var body: some View {
    RemoteContent(remote: remote, retry: load) { log in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 10) {
          if log.pruned {
            Label(
              "Log pruned: agentd deletes a run's log 4 hours after it ends. "
                + "Only how it ended is kept.",
              systemImage: "archivebox"
            )
            .font(.footnote)
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("log.pruned")
          }
          if log.truncated {
            Text("Older entries are on your Mac (agenttop).")
              .font(.caption).foregroundStyle(.secondary)
          }
          if log.entries.isEmpty {
            Text(log.live ? "Nothing logged yet" : "No entries left")
              .foregroundStyle(.secondary)
          }
          ForEach(Array(log.entries.enumerated()), id: \.offset) { _, entry in
            LogEntryRow(entry: entry, lineLimit: nil)
            Divider()
          }
          if log.live {
            HStack(spacing: 6) {
              Spinner()
              Text("live: refreshing every 2 seconds").font(.caption)
                .foregroundStyle(.secondary)
            }
            .accessibilityIdentifier("log.live")
          }
        }
        .padding()
      }
      .defaultScrollAnchor(.bottom)
      .accessibilityIdentifier("agent.log")
    }
    .navigationTitle("Log")
    .navigationBarTitleDisplayMode(.inline)
    .liveRefresh(remote.value?.live ?? false, watching: remote.value?.live ?? false, load)
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.agentRunLog(route.id, lines: 300) })
  }
}

/// One feed entry: its tag (and source) and time over the monospaced body.
struct LogEntryRow: View {
  let entry: LogEntry
  let lineLimit: Int?

  var body: some View {
    VStack(alignment: .leading, spacing: 3) {
      HStack(spacing: 6) {
        Text(entry.tag)
          .font(.caption2.bold().monospaced())
          .foregroundStyle(LogTag.color(entry.tag))
        if let source = entry.source {
          Text(source).font(.caption2.monospaced()).foregroundStyle(.secondary)
        }
        Spacer()
        if let time = Timestamp.date(entry.ts) {
          Text(time, format: .dateTime.hour().minute().second())
            .font(.caption2.monospacedDigit())
            .foregroundStyle(.secondary)
        }
      }
      Text(entry.body)
        .font(.footnote.monospaced())
        .foregroundStyle(LogTag.isQuiet(entry.tag) ? Color.secondary : Color.primary)
        .lineLimit(lineLimit)
        .frame(maxWidth: .infinity, alignment: .leading)
        .textSelection(.enabled)
    }
    .accessibilityElement(children: .combine)
  }
}

/// Colours for the feed's tags; unknown tags are plain.
nonisolated enum LogTag {
  static func color(_ tag: String) -> Color {
    switch tag {
    case "error", "denied": .red
    case "warn": .orange
    case "ok", "result": .green
    case "tool", "step": .blue
    case "state", "note": .purple
    default: .secondary
    }
  }

  /// Entries that are context rather than output: thinking, debug, the runner's init.
  static func isQuiet(_ tag: String) -> Bool {
    ["thinking", "debug", "init", "hook"].contains(tag)
  }
}
