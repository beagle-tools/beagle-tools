import BeagleUI
import SwiftUI

/// A recap's Summary tab, like the TUI's: the PR's header and links, the Markdown write-up, then
/// each diagram, and any files the Mac couldn't read.
struct RecapSummaryView: View {
  let recap: RecapDetail

  var body: some View {
    List {
      RecapHeader(recap: recap)
      Section("Write-up") {
        if recap.summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
          Label("No write-up yet", systemImage: "hourglass")
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("recap.summary.empty")
        } else {
          MarkdownView(text: recap.summary)
            .accessibilityIdentifier("recap.summary")
        }
      }
      ForEach(recap.diagrams) { diagram in
        Section {
          RecapDiagramView(diagram: diagram)
        } header: {
          Text(diagram.name).font(.caption.monospaced()).textCase(nil)
        }
      }
      if !recap.warnings.isEmpty {
        Section("Warnings") {
          ForEach(recap.warnings, id: \.self) { warning in
            Label(warning, systemImage: "exclamationmark.triangle")
              .font(.footnote)
              .foregroundStyle(.orange)
          }
        }
        .accessibilityIdentifier("recap.warnings")
      }
    }
    .accessibilityIdentifier("recap.summaryTab")
  }
}

/// The words the header shows, kept pure so tests can read them.
nonisolated enum RecapFacts {
  /// `retry-webhooks → main`, `retry-webhooks`, or nil when neither branch is known.
  static func branches(_ m: RecapManifest) -> String? {
    switch (m.branch, m.base) {
    case (let head?, let base?): "\(head) → \(base)"
    case (let head?, nil): head
    case (nil, let base?): "→ \(base)"
    case (nil, nil): nil
    }
  }

  /// `+120 −14 · 6 files`.
  static func size(_ m: RecapManifest) -> String {
    "+\(m.additions) −\(m.deletions) · \(m.files) \(m.files == 1 ? "file" : "files")"
  }

  /// The PR's timestamps the manifest has, oldest first: (`opened`, …), (`updated`, …),
  /// (`merged`, …).
  static func times(_ m: RecapManifest) -> [(label: String, timestamp: String)] {
    [("opened", m.created), ("updated", m.updated), ("merged", m.mergedAt)].compactMap { pair in
      pair.1.map { (label: pair.0, timestamp: $0) }
    }
  }
}

/// `owner/repo#n`, the title, state, author, branches, size and times, then the ticket and GitHub
/// links.
private struct RecapHeader: View {
  let recap: RecapDetail

  private var m: RecapManifest { recap.manifest }

  var body: some View {
    Section {
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          Text(m.label)
            .font(.subheadline.monospaced())
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("recap.id")
          Spacer()
          RecapStateBadge(state: m.state)
          if recap.archived {
            Label("archived", systemImage: "archivebox")
              .font(.caption)
              .foregroundStyle(.secondary)
          }
        }
        Text(m.title)
          .font(.headline)
          .accessibilityIdentifier("recap.title")
        if let author = m.author {
          Label(author, systemImage: "person").font(.caption).foregroundStyle(.secondary)
        }
        if let branches = RecapFacts.branches(m) {
          Label(branches, systemImage: "arrow.triangle.branch")
            .font(.caption.monospaced())
            .foregroundStyle(.secondary)
        }
        Text(RecapFacts.size(m))
          .font(.caption.monospacedDigit())
          .foregroundStyle(.secondary)
          .accessibilityIdentifier("recap.size")
        ForEach(RecapFacts.times(m), id: \.label) { time in
          if let when = ago(time.timestamp) {
            Text("\(time.label) \(when)").font(.caption).foregroundStyle(.secondary)
          }
        }
      }
      .textSelection(.enabled)
      if let ticket = m.ticket {
        if let link = m.ticketUrl.flatMap(URL.init(string:)) {
          Link(destination: link) { Label(ticket, systemImage: "ticket") }
            .accessibilityIdentifier("recap.ticket")
        } else {
          Label(ticket, systemImage: "ticket")
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("recap.ticket")
        }
      }
      if let link = URL(string: m.url) {
        Link(destination: link) {
          Label("Open on GitHub", systemImage: "arrow.up.right.square")
        }
        .accessibilityIdentifier("recap.github")
      }
    }
  }
}

/// One ASCII diagram in monospace, scrolling sideways so wide art never wraps.
struct RecapDiagramView: View {
  let diagram: RecapDiagram

  var body: some View {
    ScrollView(.horizontal) {
      Text(diagram.text.trimmingCharacters(in: .newlines))
        .font(.system(.caption, design: .monospaced))
        .fixedSize(horizontal: true, vertical: false)
        .textSelection(.enabled)
        .padding(.vertical, 4)
    }
    .accessibilityIdentifier("recap.diagram.\(diagram.name)")
  }
}

#if DEBUG
  #Preview {
    RecapSummaryView(
      recap: RecapDetail(
        id: "widgets-42", archived: false,
        manifest: RecapManifest(
          repo: "acme/widgets", number: 42, title: "ABC-123: retry webhook deliveries",
          url: "https://github.com/acme/widgets/pull/42", state: .open, author: "octocat",
          branch: "retry-webhooks", base: "main", ticket: "ABC-123",
          ticketUrl: "https://tracker.example.com/ABC-123", additions: 120, deletions: 14,
          files: 6, created: "2026-11-18T15:20:00Z", updated: "2026-11-19T09:02:00Z",
          mergedAt: nil),
        summary: "## TL;DR\n\nFailed webhook deliveries are retried with backoff.",
        diagrams: [
          RecapDiagram(
            name: "01-retry-loop",
            text: " deliver ──▶ endpoint ──▶ 2xx? ──no──▶ wait 1s, 2s, 4s, 8s ──▶ deliver again")
        ],
        warnings: []))
  }
#endif
