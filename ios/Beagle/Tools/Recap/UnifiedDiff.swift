import Foundation

// A unified diff (`git diff` output, as `/v1/recap/{id}/diff` sends it) split into files, hunks and
// lines for the Diff tab. Pure and nonisolated: the tab parses off the main actor, and tests call
// it directly.

/// What happened to one file.
nonisolated enum DiffChange: Equatable, Sendable {
  case modified, added, deleted, renamed, copied
}

/// One row of a file's diff.
nonisolated struct DiffLine: Equatable, Sendable, Identifiable {
  nonisolated enum Kind: Equatable, Sendable {
    /// `@@ -85,3 +85,5 @@ fn deliver…`.
    case hunk
    case context, added, removed
    /// `\ No newline at end of file`.
    case note
  }

  /// Its position in the file's rows.
  let id: Int
  let kind: Kind
  /// The line without its `+`, `-` or space marker (a hunk or note keeps its whole line).
  let text: String
  /// The line's number in the old file (context and removed lines).
  let old: Int?
  /// The line's number in the new file (context and added lines).
  let new: Int?
}

/// One file of the diff: its paths, what happened to it, its counts and its rows.
nonisolated struct DiffFile: Equatable, Sendable, Identifiable {
  /// Its position in the diff.
  let id: Int
  /// The path before; `nil` for an added file.
  var oldPath: String?
  /// The path after; `nil` for a deleted file.
  var newPath: String?
  var change = DiffChange.modified
  /// Git said `Binary files … differ` (or sent a binary patch): no rows.
  var binary = false
  var additions = 0
  var deletions = 0
  var lines: [DiffLine] = []

  /// The path to show: the new one, or the old one for a deleted file.
  var path: String { newPath ?? oldPath ?? "?" }

  /// The widest row, in characters (tabs as four), for laying lines out side by side.
  var columns: Int { lines.lazy.map(\.text.count).max() ?? 0 }
}

/// The unified-diff parser.
nonisolated enum UnifiedDiff {
  /// Splits `text` into files.
  ///
  /// Anything it doesn't recognise outside a hunk is skipped, and a diff cut mid-hunk (the
  /// server's 2 MB cap) keeps what arrived.
  static func parse(_ text: String) -> [DiffFile] {
    var files: [DiffFile] = []
    var file: DiffFile?
    // Lines still due in the current hunk, from its header's counts.
    var oldLeft = 0
    var newLeft = 0
    var oldLine = 0
    var newLine = 0

    func finish() {
      if let done = file { files.append(done) }
      file = nil
      oldLeft = 0
      newLeft = 0
    }
    func append(_ kind: DiffLine.Kind, _ text: Substring, old: Int? = nil, new: Int? = nil) {
      guard file != nil else { return }
      let row = DiffLine(
        id: file?.lines.count ?? 0, kind: kind,
        text: String(text).replacingOccurrences(of: "\t", with: "    "), old: old, new: new)
      file?.lines.append(row)
    }

    func header(_ line: Substring) {
      if line.hasPrefix("new file mode") {
        file?.change = .added
        file?.oldPath = nil
      } else if line.hasPrefix("deleted file mode") {
        file?.change = .deleted
        file?.newPath = nil
      } else if line.hasPrefix("rename from ") {
        file?.change = .renamed
        file?.oldPath = unquote(line.dropFirst("rename from ".count))
      } else if line.hasPrefix("rename to ") {
        file?.change = .renamed
        file?.newPath = unquote(line.dropFirst("rename to ".count))
      } else if line.hasPrefix("copy from ") {
        file?.change = .copied
        file?.oldPath = unquote(line.dropFirst("copy from ".count))
      } else if line.hasPrefix("copy to ") {
        file?.change = .copied
        file?.newPath = unquote(line.dropFirst("copy to ".count))
      } else if line.hasPrefix("Binary files ") || line.hasPrefix("GIT binary patch") {
        file?.binary = true
      }
    }

    // `\r\n` is one Character in Swift, so a CRLF file's lines split on it too.
    var rows = text.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
    if rows.last?.isEmpty == true { rows.removeLast() }
    for line in rows {
      if oldLeft > 0 || newLeft > 0 {
        switch line.first {
        case " ", nil:
          append(.context, line.dropFirst(), old: oldLine, new: newLine)
          oldLine += 1
          newLine += 1
          oldLeft -= 1
          newLeft -= 1
          continue
        case "+":
          append(.added, line.dropFirst(), new: newLine)
          file?.additions += 1
          newLine += 1
          newLeft -= 1
          continue
        case "-":
          append(.removed, line.dropFirst(), old: oldLine)
          file?.deletions += 1
          oldLine += 1
          oldLeft -= 1
          continue
        case "\\":
          append(.note, line)
          continue
        default:
          // Not a hunk row: the counts lied (a hand-edited diff); read it as a header.
          oldLeft = 0
          newLeft = 0
        }
      }
      if line.hasPrefix("diff --git ") {
        finish()
        let paths = gitPaths(line.dropFirst("diff --git ".count))
        file = DiffFile(id: files.count, oldPath: paths?.old, newPath: paths?.new)
      } else if line.hasPrefix("@@") {
        guard let hunk = hunkStart(line) else { continue }
        if file == nil { file = DiffFile(id: files.count) }
        append(.hunk, line)
        (oldLine, oldLeft, newLine, newLeft) = hunk
      } else if line.hasPrefix("--- ") {
        // A plain (non-git) diff starts each file here.
        if file == nil || file?.lines.isEmpty == false {
          finish()
          file = DiffFile(id: files.count)
        }
        let path = headerPath(line.dropFirst(4), prefix: "a/")
        file?.oldPath = path
        if path == nil { file?.change = .added }
      } else if line.hasPrefix("+++ ") {
        let path = headerPath(line.dropFirst(4), prefix: "b/")
        file?.newPath = path
        if path == nil { file?.change = .deleted }
      } else if line.hasPrefix("\\") {
        append(.note, line)
      } else if file != nil {
        header(line)
      }
    }
    finish()
    return files
  }

  /// `-85,3 +85,5` of a hunk header as (old start, old count, new start, new count); a missing
  /// count is 1.
  static func hunkStart(_ line: Substring) -> (Int, Int, Int, Int)? {
    let parts = line.split(separator: " ")
    guard parts.count >= 3, parts[0] == "@@", parts[1].hasPrefix("-"), parts[2].hasPrefix("+")
    else { return nil }
    func range(_ part: Substring) -> (Int, Int)? {
      let numbers = part.dropFirst().split(separator: ",", omittingEmptySubsequences: false)
      guard let start = numbers.first.flatMap({ Int($0) }) else { return nil }
      if numbers.count == 1 { return (start, 1) }
      guard numbers.count == 2, let count = Int(numbers[1]) else { return nil }
      return (start, count)
    }
    guard let old = range(parts[1]), let new = range(parts[2]) else { return nil }
    return (old.0, old.1, new.0, new.1)
  }

  /// The paths of `a/x b/y` (a `diff --git` line), or nil when they can't be told apart.
  static func gitPaths(_ rest: Substring) -> (old: String, new: String)? {
    // The usual case, the same path twice: `a/P b/P`.
    let chars = Array(rest)
    if chars.count % 2 == 1 {
      let half = chars.count / 2
      let left = String(chars[..<half])
      let right = String(chars[(half + 1)...])
      if chars[half] == " ", left.hasPrefix("a/"), right.hasPrefix("b/"),
        left.dropFirst(2) == right.dropFirst(2)
      {
        return (String(left.dropFirst(2)), String(right.dropFirst(2)))
      }
    }
    guard let split = rest.range(of: " b/", options: .backwards), rest.hasPrefix("a/") else {
      return nil
    }
    return (
      String(rest[rest.index(rest.startIndex, offsetBy: 2)..<split.lowerBound]),
      String(rest[split.upperBound...])
    )
  }

  /// The path of a `---`/`+++` line without its `a/`/`b/` and any timestamp; nil for /dev/null.
  static func headerPath(_ rest: Substring, prefix: String) -> String? {
    let path = unquote(rest.split(separator: "\t", maxSplits: 1).first ?? "")
    if path == "/dev/null" { return nil }
    return path.hasPrefix(prefix) ? String(path.dropFirst(prefix.count)) : path
  }

  /// A path without the quotes git puts around one with odd characters.
  static func unquote(_ path: Substring) -> String {
    if path.count >= 2, path.first == "\"", path.last == "\"" {
      return String(path.dropFirst().dropLast())
    }
    return String(path)
  }
}
