import BeagleAPI
import BeagleUI
import SwiftUI
import UIKit

/// The Diff tab of a recap (``RecapView``): the PR's unified diff, one collapsible section per
/// file with its `+`/`−` counts, then hunk headers and lines in monospace, added lines green and
/// removed ones red.
///
/// It loads `GET /v1/recap/{id}/diff` once (pull to refresh) and parses it off the main actor.
/// Rows are lazy, so a diff of thousands of lines scrolls smoothly; long lines scroll sideways.
struct RecapDiffView: View {
  let api: BeagleAPI
  let route: RecapRoute
  @State private var remote = Remote<RecapDiffPage>()
  /// The files (by ``DiffFile/id``) folded to their header.
  @State private var collapsed: Set<Int> = []

  var body: some View {
    RemoteContent(remote: remote, retry: load) { page in
      if page.files.isEmpty && !page.truncated {
        ContentUnavailableView(
          "No diff", systemImage: "plusminus",
          description: Text("Your Mac hasn't synced this PR's diff, or it changes no files.")
        )
        .accessibilityIdentifier("recap.diff.empty")
      } else {
        RecapDiffList(page: page, collapsed: $collapsed, refresh: load)
      }
    }
    .task { await load() }
  }

  private func load() async {
    let id = route.id
    let result = await Remote.fetch {
      let diff = try await api.recapDiff(id: id)
      return await Task.detached(priority: .userInitiated) { RecapDiffPage(diff) }.value
    }
    remote.apply(result)
  }
}

/// A parsed diff, ready to lay out.
nonisolated struct RecapDiffPage: Equatable, Sendable {
  /// Lines wider than this many characters are cut with `…` rather than widening every row.
  static let maxColumns = 400

  let files: [DiffFile]
  /// The server cut the diff at 2 MB.
  let truncated: Bool
  /// The widest line, capped at ``maxColumns``.
  let columns: Int
  /// The digits of the largest line number, for the gutter.
  let digits: Int
  let additions: Int
  let deletions: Int

  init(_ diff: RecapDiff) {
    files = UnifiedDiff.parse(diff.diff)
    truncated = diff.truncated
    columns = min(files.lazy.map(\.columns).max() ?? 0, Self.maxColumns)
    let largest = files.lazy.flatMap(\.lines).map { max($0.old ?? 0, $0.new ?? 0) }.max() ?? 0
    digits = String(largest).count
    additions = files.reduce(0) { $0 + $1.additions }
    deletions = files.reduce(0) { $0 + $1.deletions }
  }

  /// The rows to show, one flat list with ids unique across files (nested `ForEach`es in a
  /// `LazyVStack` reuse rows of one file for another): each file's header, then its lines
  /// unless it is folded, or a note when it has none.
  func rows(collapsed: Set<Int>) -> [RecapDiffRow] {
    var out: [RecapDiffRow] = []
    for file in files {
      let base = file.id << 32
      out.append(RecapDiffRow(id: base, kind: .header(file)))
      if collapsed.contains(file.id) { continue }
      if file.lines.isEmpty { out.append(RecapDiffRow(id: base + 1, kind: .empty(file))) }
      out += file.lines.map { RecapDiffRow(id: base + 2 + $0.id, kind: .line($0)) }
    }
    return out
  }

  /// `3 files · +120 −14`.
  var size: String {
    "\(files.count) \(files.count == 1 ? "file" : "files") · +\(additions) −\(deletions)"
  }
}

/// One row of the Diff tab's list.
nonisolated struct RecapDiffRow: Identifiable, Sendable {
  nonisolated enum Kind: Sendable {
    case header(DiffFile)
    /// A file with no lines (binary, renamed or mode-only).
    case empty(DiffFile)
    case line(DiffLine)
  }

  let id: Int
  let kind: Kind
}

/// The whole diff in one lazy stack that scrolls both ways.
private struct RecapDiffList: View {
  let page: RecapDiffPage
  @Binding var collapsed: Set<Int>
  let refresh: () async -> Void

  /// The width of one character of the rows' font, so every row is as wide as the widest.
  private var charWidth: CGFloat {
    let size = UIFont.preferredFont(forTextStyle: .caption1).pointSize
    let font = UIFont.monospacedSystemFont(ofSize: size, weight: .regular)
    return ("0" as NSString).size(withAttributes: [.font: font]).width
  }

  var body: some View {
    GeometryReader { geo in
      let char = charWidth
      let gutter = CGFloat(page.digits + 1) * char
      let width = max(geo.size.width, gutter + CGFloat(page.columns + 3) * char)
      ScrollView([.vertical, .horizontal]) {
        LazyVStack(alignment: .leading, spacing: 0) {
          Text(page.size)
            .font(.caption.monospacedDigit())
            .foregroundStyle(.secondary)
            .padding(.horizontal)
            .padding(.vertical, 6)
            .frame(width: geo.size.width, alignment: .leading)
            .accessibilityIdentifier("recap.diff.size")
          if page.truncated {
            Label(
              "This diff is over 2 MB, so it stops early. Read the rest on GitHub.",
              systemImage: "scissors"
            )
            .font(.footnote)
            .foregroundStyle(.orange)
            .padding(.horizontal)
            .padding(.vertical, 8)
            .frame(width: geo.size.width, alignment: .leading)
            .background(.orange.opacity(0.12))
            .accessibilityIdentifier("recap.diff.truncated")
          }
          ForEach(page.rows(collapsed: collapsed)) { row in
            switch row.kind {
            case .header(let file):
              let folded = collapsed.contains(file.id)
              RecapDiffFileHeader(file: file, folded: folded) {
                if folded { collapsed.remove(file.id) } else { collapsed.insert(file.id) }
              }
              .frame(width: geo.size.width)
            case .empty(let file):
              Text(RecapDiffFileHeader.emptyNote(file))
                .font(.caption.italic())
                .foregroundStyle(.secondary)
                .padding(.horizontal)
                .padding(.vertical, 6)
                .frame(width: geo.size.width, alignment: .leading)
            case .line(let line):
              RecapDiffLineRow(line: line, gutter: gutter, width: width)
            }
          }
        }
        .frame(width: width, alignment: .leading)
      }
      .refreshable { await refresh() }
      .accessibilityIdentifier("recap.diff")
    }
  }
}

/// A file's header: fold chevron, what happened to it, its path, and its counts.
private struct RecapDiffFileHeader: View {
  let file: DiffFile
  let folded: Bool
  let toggle: () -> Void

  /// What a file with no rows shows instead.
  static func emptyNote(_ file: DiffFile) -> String {
    if file.binary { return "Binary file, not shown" }
    switch file.change {
    case .renamed: return "Renamed without changes"
    case .copied: return "Copied without changes"
    case .added: return "Empty file added"
    case .deleted: return "Empty file deleted"
    case .modified: return "Only its mode changed"
    }
  }

  private var title: String {
    switch file.change {
    case .renamed, .copied:
      if let old = file.oldPath, let new = file.newPath, old != new { return "\(old) → \(new)" }
      return file.path
    default: return file.path
    }
  }

  private var badge: (word: String, color: Color)? {
    switch file.change {
    case .added: ("new", .green)
    case .deleted: ("deleted", .red)
    case .renamed: ("renamed", .blue)
    case .copied: ("copied", .blue)
    case .modified: nil
    }
  }

  var body: some View {
    Button(action: toggle) {
      HStack(spacing: 6) {
        Image(systemName: folded ? "chevron.right" : "chevron.down")
          .font(.caption.bold())
          .foregroundStyle(.secondary)
          .frame(width: 14)
        if let badge {
          Text(badge.word)
            .font(.caption2.bold())
            .foregroundStyle(badge.color)
            .padding(.horizontal, 5)
            .padding(.vertical, 1)
            .background(badge.color.opacity(0.15), in: Capsule())
        }
        Text(title)
          .font(.caption.monospaced().bold())
          .lineLimit(1)
          .truncationMode(.head)
        Spacer(minLength: 4)
        if file.binary {
          Text("binary").font(.caption2).foregroundStyle(.secondary)
        } else {
          Text("+\(file.additions)").foregroundStyle(.green)
          Text("−\(file.deletions)").foregroundStyle(.red)
        }
      }
      .font(.caption.monospacedDigit())
      .padding(.horizontal)
      .padding(.vertical, 8)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(Color(uiColor: .secondarySystemBackground))
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier("recap.diff.file.\(file.path)")
    .accessibilityHint(folded ? "Shows this file's changes" : "Hides this file's changes")
  }
}

/// One row: the line number, the `+`/`−` marker and the text, on a green or red band.
private struct RecapDiffLineRow: View {
  let line: DiffLine
  let gutter: CGFloat
  let width: CGFloat

  private var marker: String {
    switch line.kind {
    case .added: "+"
    case .removed: "-"
    case .context: " "
    case .hunk, .note: ""
    }
  }

  private var band: Color {
    switch line.kind {
    case .added: .green.opacity(0.16)
    case .removed: .red.opacity(0.16)
    case .hunk: .blue.opacity(0.1)
    case .context, .note: .clear
    }
  }

  var body: some View {
    HStack(spacing: 0) {
      Text(verbatim: (line.kind == .removed ? line.old : line.new).map(String.init) ?? "")
        .foregroundStyle(.tertiary)
        .frame(width: gutter, alignment: .trailing)
        .padding(.trailing, 4)
      Text(verbatim: marker + line.text)
        .foregroundStyle(
          line.kind == .hunk ? Color.blue : line.kind == .note ? .secondary : .primary
        )
        .italic(line.kind == .note)
        .lineLimit(1)
    }
    .font(.system(.caption, design: .monospaced))
    .padding(.vertical, 1)
    .frame(width: width, alignment: .leading)
    .background(band)
  }
}

#if DEBUG
  #Preview {
    NavigationStack {
      RecapDiffList(
        page: RecapDiffPage(
          RecapDiff(
            id: "widgets-42",
            diff: """
              diff --git a/src/hooks.rs b/src/hooks.rs
              --- a/src/hooks.rs
              +++ b/src/hooks.rs
              @@ -85,3 +85,5 @@ fn deliver(hook: &Hook) -> Result<()> {
                   let body = hook.payload();
              -    send(body)
              +    let backoff = Backoff::new(5);
              +    backoff.retry(|| send(body))
               }
              diff --git a/logo.png b/logo.png
              Binary files a/logo.png and b/logo.png differ
              """, truncated: true)),
        collapsed: .constant([]), refresh: {})
    }
  }
#endif
