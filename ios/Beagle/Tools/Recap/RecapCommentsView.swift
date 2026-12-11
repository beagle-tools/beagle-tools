import BeagleAPI
import BeagleUI
import SwiftUI

/// The Comments tab of a recap (``RecapView``): the PR's threads as your Mac last synced them,
/// unread ones first, each with its comments and the agent's review.
///
/// Read-only: viewing a thread here marks nothing read (that stays with `beagle recap` on the
/// Mac), and the server never calls GitHub.
struct RecapCommentsView: View {
  let api: BeagleAPI
  let route: RecapRoute
  @State private var remote = Remote<RecapComments>()

  /// Unread threads first; otherwise the server's order (the TUI's).
  nonisolated static func ordered(_ threads: [RecapThread]) -> [RecapThread] {
    threads.filter { !$0.read } + threads.filter(\.read)
  }

  var body: some View {
    RemoteContent(remote: remote, retry: load) { answer in
      List {
        Section {
          Label(Self.synced(answer.fetched), systemImage: "arrow.triangle.2.circlepath")
            .font(.footnote)
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("recap.comments.fetched")
        }
        if answer.threads.isEmpty {
          ContentUnavailableView(
            "No comments", systemImage: "text.bubble",
            description: Text(
              answer.fetched == nil
                ? "Sync this PR's comments on your Mac with `beagle recap comments sync`."
                : "Nobody has commented on this PR yet.")
          )
          .listRowBackground(Color.clear)
          .accessibilityIdentifier("recap.comments.empty")
        }
        ForEach(Self.ordered(answer.threads)) { thread in
          Section {
            RecapThreadView(thread: thread)
          }
        }
      }
      .accessibilityIdentifier("recap.comments")
    }
    .autoRefresh(load)
  }

  /// `Synced 5 minutes ago`, or that it never was.
  nonisolated static func synced(_ fetched: String?) -> String {
    guard let fetched, let date = Timestamp.date(fetched) else { return "Never synced" }
    return "Synced \(date.formatted(.relative(presentation: .named)))"
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.recapComments(id: route.id) })
  }
}

/// One thread: where it is and its chips, its comments, then the agent's review.
struct RecapThreadView: View {
  let thread: RecapThread

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 6) {
        if !thread.read {
          Circle()
            .fill(.blue)
            .frame(width: 8, height: 8)
            .accessibilityLabel("unread")
            .accessibilityIdentifier("recap.thread.unread.\(thread.id)")
        }
        Image(systemName: thread.kind.systemImage)
          .font(.caption)
          .foregroundStyle(.secondary)
          .accessibilityLabel(thread.kind.word)
        Text(thread.place)
          .font(.caption.monospaced())
          .foregroundStyle(.secondary)
          .lineLimit(1)
          .truncationMode(.head)
        Spacer(minLength: 4)
        if thread.kind == .review, let state = thread.state {
          RecapChip(text: RecapReviewState.word(state), color: RecapReviewState.color(state))
        }
        if thread.resolved { RecapChip(text: "resolved", color: .green) }
        if thread.outdated { RecapChip(text: "outdated", color: .orange) }
      }
      ForEach(thread.comments) { comment in
        RecapCommentRow(comment: comment)
      }
      if let review = thread.review {
        RecapReviewCallout(id: thread.id, review: review)
      }
    }
    .padding(.vertical, 4)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("recap.thread.\(thread.id)")
  }
}

/// One comment: author, when, the Markdown body and a link to it on GitHub.
///
/// Bots and ignored authors (`context`) are dimmed.
private struct RecapCommentRow: View {
  let comment: RecapComment

  private var dimmed: Bool { comment.bot || comment.context }

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 4) {
        Text(comment.author).font(.caption.bold())
        if comment.bot { Text("· bot").font(.caption) }
        if let when = ago(comment.created) { Text("· \(when)").font(.caption) }
        Spacer(minLength: 4)
        if let link = URL(string: comment.url) {
          Link(destination: link) {
            Image(systemName: "arrow.up.right.square")
              .accessibilityLabel("Open on GitHub")
          }
          .font(.caption)
          .buttonStyle(.borderless)
          .accessibilityIdentifier("recap.comment.github.\(comment.id)")
        }
      }
      .foregroundStyle(.secondary)
      MarkdownView(text: comment.body)
        .font(dimmed ? .footnote : .subheadline)
        .foregroundStyle(dimmed ? .secondary : .primary)
        .accessibilityIdentifier("recap.comment.\(comment.id)")
    }
    .opacity(dimmed ? 0.7 : 1)
  }
}

/// The agent's review of a thread: its "In short" answer, the rest behind a disclosure, and a
/// warning when people replied after it was written.
private struct RecapReviewCallout: View {
  let id: String
  let review: RecapReview
  @State private var expanded = false

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 6) {
        Label("Agent review", systemImage: "sparkles")
          .font(.caption.bold())
          .foregroundStyle(.purple)
        if !review.current {
          RecapChip(text: "out of date", color: .orange)
            .accessibilityIdentifier("recap.review.stale.\(id)")
        }
      }
      inline(review.inShort)
        .font(.subheadline)
        .textSelection(.enabled)
      if !review.markdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        DisclosureGroup(expanded ? "Less" : "More", isExpanded: $expanded) {
          MarkdownView(text: review.markdown)
            .font(.subheadline)
            .padding(.top, 4)
        }
        .font(.caption)
        .accessibilityIdentifier("recap.review.more.\(id)")
      }
    }
    .padding(10)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(.purple.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("recap.review.\(id)")
  }
}

#if DEBUG
  #Preview {
    List {
      Section {
        RecapThreadView(
          thread: RecapThread(
            id: "t-901", kind: .inline, path: "src/hooks.rs", line: 88, resolved: false,
            outdated: true, state: nil, place: "src/hooks.rs:88", read: false,
            comments: [
              RecapComment(
                id: "901", author: "octocat", bot: false, context: false,
                created: "2026-11-19T08:50:00Z", body: "Should this **back off**?",
                url: "https://github.com/acme/widgets/pull/42#discussion_r901")
            ],
            review: RecapReview(
              inShort: "Yes: the reply already adds a backoff.",
              markdown: "## Detail\n\nCap the total wait.", current: false)))
      }
    }
  }
#endif
