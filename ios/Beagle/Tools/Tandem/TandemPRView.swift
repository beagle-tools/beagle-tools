import BeagleAPI
import BeagleUI
import SwiftUI

/// One PR's review, like the `beagle tandem` TUI's Summary and Comments tabs: the header and
/// verdict, the agent's Markdown summary, and its local comments grouped by file.
///
/// Read-only: posting, approving and re-queueing stay on the Mac.
struct TandemPRView: View {
  let api: BeagleAPI
  let route: TandemPRRoute
  @State private var remote = Remote<TandemPR>()
  /// The server answered 404: tandem has no review store for this PR yet.
  @State private var missing = false

  /// The comments on one file, in the server's order.
  nonisolated struct FileComments: Equatable {
    let path: String
    let comments: [TandemComment]
  }

  /// Root comments grouped by file, files in the order they first appear.
  nonisolated static func files(_ comments: [TandemComment]) -> [FileComments] {
    var order: [String] = []
    var grouped: [String: [TandemComment]] = [:]
    for comment in comments {
      if grouped[comment.path] == nil { order.append(comment.path) }
      grouped[comment.path, default: []].append(comment)
    }
    return order.map { FileComments(path: $0, comments: grouped[$0] ?? []) }
  }

  /// Whether `error` is the server's 404 for a PR tandem has no review store for.
  nonisolated static func isMissing(_ error: Error) -> Bool {
    if case .server(status: 404, _, _) = error as? APIError { return true }
    return false
  }

  var body: some View {
    Group {
      if missing && remote.value == nil {
        ContentUnavailableView {
          Label("No review yet", systemImage: "text.badge.xmark")
        } description: {
          Text(
            "Tandem has nothing stored for \(route.label). Queue it on your Mac with "
              + "`beagle tandem add \(route.label)`.")
        } actions: {
          Button("Try again") { Task { await load() } }
        }
        .accessibilityIdentifier("tandem.pr.missing")
      } else {
        RemoteContent(remote: remote, retry: load) { pr in
          List {
            TandemPRHeader(pr: pr)
            TandemSummarySection(summary: pr.summary)
            if pr.comments.isEmpty {
              Section("Comments") {
                Text(pr.summary == nil ? "No comments until the review runs." : "No comments.")
                  .foregroundStyle(.secondary)
              }
            } else {
              ForEach(Self.files(pr.comments), id: \.path) { file in
                Section {
                  ForEach(file.comments) { TandemCommentView(comment: $0) }
                } header: {
                  Text(file.path).font(.caption.monospaced()).textCase(nil)
                }
              }
            }
          }
          .accessibilityIdentifier("tandem.pr")
        }
      }
    }
    .navigationTitle(route.label)
    .navigationBarTitleDisplayMode(.inline)
    .autoRefresh(load)
  }

  private func load() async {
    let result = await Remote.fetch {
      try await api.tandemPR(repo: route.repo, number: route.number)
    }
    switch result {
    case .failure(let error): missing = Self.isMissing(error)
    case .success: missing = false
    case nil: break
    }
    remote.apply(result)
  }
}

/// `owner/repo#n`, the title, author and state, the verdict, and the link to GitHub.
private struct TandemPRHeader: View {
  let pr: TandemPR

  var body: some View {
    Section {
      VStack(alignment: .leading, spacing: 6) {
        Text("\(pr.repo)#\(pr.number)")
          .font(.subheadline.monospaced())
          .foregroundStyle(.secondary)
          .accessibilityIdentifier("tandem.pr.id")
        Text(pr.title ?? "Fetching details…")
          .font(.headline)
          .foregroundStyle(pr.title == nil ? .secondary : .primary)
          .accessibilityIdentifier("tandem.pr.title")
        HStack(spacing: 8) {
          if let author = pr.author {
            Label(author, systemImage: "person").font(.caption)
          }
          if let state = pr.state {
            Text(state == .unknown ? "other" : state.rawValue)
              .font(.caption.bold())
              .foregroundStyle(state.color)
          }
        }
        .foregroundStyle(.secondary)
      }
      .textSelection(.enabled)
      if let verdict = pr.verdict {
        HStack {
          TandemVerdictBadge(verdict: verdict)
          Text(verdict.label).font(.subheadline)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tandem.pr.verdict")
      }
      if let link = pr.url.flatMap(URL.init(string:)) {
        Link(destination: link) {
          Label("Open on GitHub", systemImage: "arrow.up.right.square")
        }
        .accessibilityIdentifier("tandem.pr.github")
      }
    }
  }
}

/// The agent's summary as Markdown, or the not-reviewed-yet state.
private struct TandemSummarySection: View {
  let summary: TandemSummary?

  var body: some View {
    Section {
      if let summary {
        MarkdownView(text: summary.markdown)
          .accessibilityIdentifier("tandem.pr.summary")
      } else {
        Label("Not reviewed yet", systemImage: "hourglass")
          .foregroundStyle(.secondary)
          .accessibilityIdentifier("tandem.pr.notReviewed")
      }
    } header: {
      Text("Summary")
    } footer: {
      if let summary {
        let when = ago(summary.updatedAt).map { " · \($0)" } ?? ""
        Text("\(summary.agent) · \(summary.headSha)\(when)")
      }
    }
  }
}

extension TandemPRState {
  var color: Color {
    switch self {
    case .open: .green
    case .merged: .purple
    case .closed: .red
    case .unknown: .secondary
    }
  }
}
