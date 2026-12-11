import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The Diff tab's unified-diff parser.
struct UnifiedDiffTests {
  let stub = StubServer()

  @Test func theFixtureSplitsIntoFilesWithCounts() async throws {
    stub.serve(["/v1/recap/widgets-42/diff": Fixture.data("recap-diff")])
    let diff = try await stub.api().recapDiff(id: "widgets-42")
    let files = UnifiedDiff.parse(diff.diff)

    #expect(files.map(\.path) == ["src/hooks.rs", "src/retry.rs"])
    #expect(files.map(\.change) == [.modified, .added])
    #expect(files[0].additions == 2 && files[0].deletions == 1)
    #expect(files[1].additions == 3 && files[1].deletions == 0)
    #expect(files[1].oldPath == nil)

    let page = RecapDiffPage(diff)
    #expect(page.size == "2 files · +5 −1")
    #expect(page.digits == 2)
    #expect(!page.truncated)
  }

  @Test func hunkHeadersSetLineNumbers() throws {
    let files = UnifiedDiff.parse(
      """
      diff --git a/a.txt b/a.txt
      --- a/a.txt
      +++ b/a.txt
      @@ -10,3 +10,3 @@ fn main() {
       one
      -two
      +deux
       three
      @@ -40 +40 @@
      -x
      +y
      """)
    let lines = try #require(files.first?.lines)
    #expect(
      lines.map(\.kind) == [.hunk, .context, .removed, .added, .context, .hunk, .removed, .added])
    #expect(lines[0].text == "@@ -10,3 +10,3 @@ fn main() {")
    #expect(lines[1].old == 10 && lines[1].new == 10)
    #expect(lines[2].old == 11 && lines[2].new == nil)
    #expect(lines[3].old == nil && lines[3].new == 11)
    #expect(lines[4].old == 12 && lines[4].new == 12)
    #expect(lines[6].old == 40 && lines[7].new == 40)
    #expect(lines.map(\.id) == Array(0..<8))
    #expect(
      UnifiedDiff.hunkStart("@@ -0,0 +1,3 @@").map { [$0.0, $0.1, $0.2, $0.3] } == [0, 0, 1, 3])
    #expect(UnifiedDiff.hunkStart("@@ nonsense @@") == nil)
  }

  @Test func renamesDeletesAndBinaries() {
    let files = UnifiedDiff.parse(
      """
      diff --git a/old name.rs b/new name.rs
      similarity index 100%
      rename from old name.rs
      rename to new name.rs
      diff --git a/src/a.rs b/src/b.rs
      similarity index 90%
      rename from src/a.rs
      rename to src/b.rs
      --- a/src/a.rs
      +++ b/src/b.rs
      @@ -1 +1 @@
      -a
      +b
      diff --git a/gone.rs b/gone.rs
      deleted file mode 100644
      --- a/gone.rs
      +++ /dev/null
      @@ -1,2 +0,0 @@
      -x
      -y
      diff --git a/logo.png b/logo.png
      Binary files a/logo.png and b/logo.png differ
      diff --git a/icon.png b/icon.png
      new file mode 100644
      GIT binary patch
      literal 5
      Mc${NkU|?Vb00031000
      diff --git a/run.sh b/run.sh
      old mode 100644
      new mode 100755
      """)
    #expect(files.count == 6)
    #expect(files[0].change == .renamed)
    #expect(files[0].oldPath == "old name.rs" && files[0].newPath == "new name.rs")
    #expect(files[0].lines.isEmpty)
    #expect(files[1].change == .renamed && files[1].oldPath == "src/a.rs")
    #expect(files[1].path == "src/b.rs" && files[1].additions == 1 && files[1].deletions == 1)
    #expect(files[2].change == .deleted && files[2].path == "gone.rs" && files[2].deletions == 2)
    #expect(files[3].binary && files[3].change == .modified && files[3].lines.isEmpty)
    #expect(files[4].binary && files[4].change == .added && files[4].path == "icon.png")
    #expect(files[4].lines.isEmpty)
    #expect(files[5].change == .modified && files[5].lines.isEmpty && !files[5].binary)
  }

  @Test func theNoNewlineMarkerIsANoteNotALine() throws {
    let files = UnifiedDiff.parse(
      """
      diff --git a/a.txt b/a.txt
      --- a/a.txt
      +++ b/a.txt
      @@ -1 +1 @@
      -old
      \\ No newline at end of file
      +new
      \\ No newline at end of file
      """)
    let file = try #require(files.first)
    #expect(file.lines.map(\.kind) == [.hunk, .removed, .note, .added, .note])
    #expect(file.lines[2].text == "\\ No newline at end of file")
    #expect(file.additions == 1 && file.deletions == 1)
  }

  @Test func rowsThatLookLikeHeadersInsideAHunkAreLines() throws {
    let files = UnifiedDiff.parse(
      """
      diff --git a/q.sql b/q.sql
      --- a/q.sql
      +++ b/q.sql
      @@ -1,2 +1,2 @@
      --- a comment
      +++ a plus
       \tindented
      """)
    let file = try #require(files.first)
    #expect(files.count == 1)
    #expect(file.lines.map(\.kind) == [.hunk, .removed, .added, .context])
    #expect(file.lines[1].text == "-- a comment")
    #expect(file.lines[3].text == "    indented")
  }

  @Test func aDiffCutMidHunkKeepsWhatArrived() throws {
    let files = UnifiedDiff.parse(
      "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,100 +1,100 @@\n x\n-y\n+z")
    let file = try #require(files.first)
    #expect(file.lines.count == 4)
    #expect(file.additions == 1)
  }

  @Test func plainDiffsCRLFAndEmptyText() {
    #expect(UnifiedDiff.parse("").isEmpty)
    let plain = UnifiedDiff.parse(
      "--- a.txt\t2026-01-01\n+++ a.txt\n@@ -1 +1 @@\n-a\n+b\n--- b.txt\n+++ b.txt\n@@ -1 +1 @@\n-c\n+d\n"
    )
    #expect(plain.map(\.path) == ["a.txt", "b.txt"])
    let crlf = UnifiedDiff.parse(
      "diff --git a/w b/w\r\n--- a/w\r\n+++ b/w\r\n@@ -1 +1 @@\r\n-a\r\n+b\r\n")
    #expect(crlf.first?.lines.map(\.text) == ["@@ -1 +1 @@", "a", "b"])
  }

  @Test func gitPathsHandleSpacesAndDifferingNames() {
    #expect(
      UnifiedDiff.gitPaths("a/x y.rs b/x y.rs").map { [$0.old, $0.new] } == ["x y.rs", "x y.rs"])
    #expect(
      UnifiedDiff.gitPaths("a/one.rs b/two.rs").map { [$0.old, $0.new] } == ["one.rs", "two.rs"])
    #expect(UnifiedDiff.gitPaths("nonsense") == nil)
  }

  @Test func veryWideLinesAreCapped() {
    let wide = String(repeating: "x", count: 5000)
    let page = RecapDiffPage(
      RecapDiff(
        id: "w", diff: "diff --git a/w b/w\n--- a/w\n+++ b/w\n@@ -0,0 +1 @@\n+\(wide)\n",
        truncated: true))
    #expect(page.columns == RecapDiffPage.maxColumns)
    #expect(page.truncated)
  }

  @Test func rowsAreUniqueAcrossFilesAndFoldedFilesKeepOnlyTheirHeader() {
    let page = RecapDiffPage(
      RecapDiff(
        id: "w",
        diff: "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-x\n+y\n"
          + "diff --git a/b b/b\n--- a/b\n+++ b/b\n@@ -1 +1 @@\n-x\n+y\n"
          + "diff --git a/i.png b/i.png\nBinary files a/i.png and b/i.png differ\n",
        truncated: false))
    let open = page.rows(collapsed: [])
    #expect(open.count == 4 + 4 + 2)
    #expect(Set(open.map(\.id)).count == open.count)
    #expect(page.rows(collapsed: [0]).count == 1 + 4 + 2)
  }
}
