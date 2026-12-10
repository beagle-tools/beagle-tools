import BeagleUI
import SwiftUI

/// One local review comment: where it points, its severity and status, the body, an optional
/// suggestion in monospace, and its replies indented beneath it.
struct TandemCommentView: View {
  let comment: TandemComment
  var isReply = false

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 6) {
        if !isReply {
          Text(comment.location)
            .font(.caption.monospaced())
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .truncationMode(.head)
        }
        TandemChip(text: comment.severity.word, color: comment.severity.color)
        TandemChip(text: comment.status.word, color: comment.status.color)
        if comment.posted {
          Image(systemName: "paperplane")
            .font(.caption)
            .foregroundStyle(.secondary)
            .accessibilityLabel("posted to GitHub")
        }
      }
      HStack(spacing: 4) {
        Text(comment.author).font(.caption.bold())
        if let tag = comment.tag { Text("· \(tag)").font(.caption) }
        if let when = ago(comment.createdAt) { Text("· \(when)").font(.caption) }
      }
      .foregroundStyle(.secondary)
      inline(comment.body)
        .font(.subheadline)
        .textSelection(.enabled)
      if let suggestion = comment.suggestion {
        ScrollView(.horizontal, showsIndicators: false) {
          Text(suggestion)
            .font(.system(.caption, design: .monospaced))
            .fixedSize()
            .padding(8)
            .textSelection(.enabled)
        }
        .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
        .accessibilityIdentifier("tandem.comment.suggestion.\(comment.id)")
      }
      ForEach(comment.replies) { reply in
        TandemCommentView(comment: reply, isReply: true)
          .padding(.leading, 12)
          .overlay(alignment: .leading) {
            Rectangle().fill(.tertiary).frame(width: 2)
          }
          .padding(.top, 4)
      }
    }
    .padding(.vertical, 2)
    .accessibilityIdentifier("tandem.comment.\(comment.id)")
  }
}

/// A small coloured capsule for a severity or status.
struct TandemChip: View {
  let text: String
  let color: Color

  var body: some View {
    Text(text)
      .font(.caption2.bold())
      .foregroundStyle(color)
      .padding(.horizontal, 5)
      .padding(.vertical, 1)
      .background(color.opacity(0.15), in: Capsule())
  }
}

extension TandemSeverity {
  /// The word on its chip; a value this app doesn't know shows as "other".
  nonisolated var word: String { self == .unknown ? "other" : rawValue }

  var color: Color {
    switch self {
    case .blocker: .red
    case .issue: .orange
    case .suggestion: .cyan
    case .info, .unknown: .secondary
    }
  }
}

extension TandemCommentStatus {
  /// The word on its chip; a value this app doesn't know shows as "other".
  nonisolated var word: String { self == .unknown ? "other" : rawValue }

  var color: Color {
    switch self {
    case .open: .yellow
    case .accepted, .resolved: .green
    case .rejected: .red
    case .archived, .unknown: .secondary
    }
  }
}
