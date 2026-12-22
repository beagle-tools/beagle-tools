//! Tests for the unified-diff parser.
#![allow(clippy::unwrap_used)]

use super::*;

const SAMPLE: &str = "\
diff --git a/src/main.rs b/src/main.rs
index 1234567..89abcde 100644
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,4 +1,5 @@ fn main
 fn main() {
-    println!(\"hello\");
+    println!(\"hello, tandem\");
+    println!(\"yip yip\");
 }
diff --git a/README.md b/README.md
new file mode 100644
index 0000000..e69de29
--- /dev/null
+++ b/README.md
@@ -0,0 +1,1 @@
+# Tandem
";

#[test]
fn parses_two_files() {
    let files = parse_unified_diff(SAMPLE).unwrap();
    assert_eq!(files.len(), 2);

    let main = &files[0];
    assert_eq!(main.new_path, "src/main.rs");
    assert_eq!(main.status, FileStatus::Modified);
    assert_eq!(main.additions, 2);
    assert_eq!(main.deletions, 1);
    assert_eq!(main.hunks[0].section, "fn main");

    let readme = &files[1];
    assert_eq!(readme.status, FileStatus::Added);
    assert_eq!(readme.new_path, "README.md");
    assert_eq!(readme.additions, 1);
}

#[test]
fn line_numbers_advance_correctly() {
    let files = parse_unified_diff(SAMPLE).unwrap();
    let lines = &files[0].hunks[0].lines;
    // context "fn main() {" occupies old 1 / new 1
    assert_eq!(lines[0].old_line, Some(1));
    assert_eq!(lines[0].new_line, Some(1));
    // removed println is old line 2
    assert_eq!(lines[1].kind, LineKind::Removed);
    assert_eq!(lines[1].old_line, Some(2));
    // added lines are new 2 and 3
    assert_eq!(lines[2].new_line, Some(2));
    assert_eq!(lines[3].new_line, Some(3));
    // closing brace context: old 3 / new 4
    assert_eq!(lines[4].old_line, Some(3));
    assert_eq!(lines[4].new_line, Some(4));
}

#[test]
fn binary_files_flagged() {
    let diff = "diff --git a/img.png b/img.png\nBinary files a/img.png and b/img.png differ\n";
    let files = parse_unified_diff(diff).unwrap();
    assert!(files[0].is_binary);
    assert!(files[0].hunks.is_empty());
}

#[test]
fn malformed_hunk_header_errors() {
    let diff = "diff --git a/x b/x\n@@ nonsense @@\n";
    assert!(parse_unified_diff(diff).is_err());
}

#[test]
fn text_before_the_first_file_is_ignored() {
    let diff = format!("From abc Mon Sep 17 00:00:00 2001\nSubject: x\n\n{SAMPLE}");
    let files = parse_unified_diff(&diff).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].new_path, "src/main.rs");
}

#[test]
fn deleted_file_is_removed_and_displays_its_old_path() {
    let diff = "diff --git a/gone.txt b/gone.txt\ndeleted file mode 100644\n--- a/gone.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-one\n-two\n";
    let file = &parse_unified_diff(diff).unwrap()[0];
    assert_eq!(file.status, FileStatus::Removed);
    assert_eq!(file.deletions, 2);
    assert_eq!(file.display_path(), "gone.txt");
}

#[test]
fn rename_is_flagged_and_displays_the_new_path() {
    let diff = "diff --git a/old.rs b/new.rs\nsimilarity index 100%\nrename from old.rs\nrename to new.rs\n";
    let file = &parse_unified_diff(diff).unwrap()[0];
    assert_eq!(file.status, FileStatus::Renamed);
    assert_eq!(file.old_path, "old.rs");
    assert_eq!(file.display_path(), "new.rs");
    assert!(file.hunks.is_empty());
}

#[test]
fn paths_with_spaces_fall_back_to_the_whole_header() {
    let diff = "diff --git a/my file b/my file\n";
    let file = &parse_unified_diff(diff).unwrap()[0];
    assert_eq!(file.old_path, "a/my file b/my file");
    assert_eq!(file.new_path, "a/my file b/my file");
}

#[test]
fn blank_and_no_newline_lines_inside_a_hunk() {
    let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3 +3 @@\n-a\n\\ No newline at end of file\n+b\n\n";
    let file = &parse_unified_diff(diff).unwrap()[0];
    let hunk = &file.hunks[0];
    // a bare `-3` / `+3` range means a count of 1
    assert_eq!((hunk.old_start, hunk.old_count), (3, 1));
    assert_eq!((hunk.new_start, hunk.new_count), (3, 1));
    assert_eq!(hunk.section, "");
    // the "\ No newline" marker is dropped; the blank line is context
    let kinds: Vec<_> = hunk.lines.iter().map(|l| l.kind).collect();
    assert_eq!(
        kinds,
        vec![LineKind::Removed, LineKind::Added, LineKind::Context]
    );
    assert_eq!(hunk.lines[2].content, "");
    assert_eq!(hunk.lines[2].old_line, Some(4));
    assert_eq!(hunk.lines[2].new_line, Some(4));
}

#[test]
fn hunk_header_without_closing_marker_still_parses() {
    let diff = "diff --git a/x b/x\n@@ -1,2 +1,2\n x\n";
    let hunk = &parse_unified_diff(diff).unwrap()[0].hunks[0];
    assert_eq!((hunk.old_start, hunk.old_count), (1, 2));
    assert_eq!(hunk.section, "");
}

#[test]
fn malformed_ranges_error_with_the_header() {
    for header in [
        "@@ 1,2 +1,2 @@",
        "@@ -1,2 @@",
        "@@ -x,2 +1 @@",
        "@@ -1 +1,y @@",
    ] {
        let diff = format!("diff --git a/x b/x\n{header}\n");
        let err = parse_unified_diff(&diff).unwrap_err();
        assert!(
            matches!(&err, TandemError::DiffParse(m) if m == &format!("malformed hunk header: {header}")),
            "{header}: {err}"
        );
    }
}
