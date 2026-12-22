// Tests fail loudly on setup errors; unwrap is the clearest way.
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::symlink;

use super::*;

/// A Cellar-like layout: `bin/beagle` → `Cellar/<version>/beagle`.
fn cellar(root: &Path, version: &str, body: &str) -> PathBuf {
    let dir = root.join("Cellar").join(version);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("beagle");
    std::fs::write(&exe, body).unwrap();
    exe
}

fn link(root: &Path, target: &Path) -> PathBuf {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join("beagle");
    let _ = std::fs::remove_file(&path);
    symlink(target, &path).unwrap();
    path
}

#[test]
fn unchanged_binary_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let old = cellar(dir.path(), "0.28.0", "old");
    let launched = link(dir.path(), &old);
    let started = Stamp::of(&launched).unwrap();
    assert_eq!(replaced(&started, &launched), None);
}

#[test]
fn relinked_to_a_new_version_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let old = cellar(dir.path(), "0.28.0", "old");
    let launched = link(dir.path(), &old);
    let started = Stamp::of(&launched).unwrap();
    let new = cellar(dir.path(), "0.29.0", "new");
    link(dir.path(), &new);
    let why = replaced(&started, &launched).unwrap();
    assert!(why.contains("0.29.0"), "{why}");
}

#[test]
fn deleted_or_rewritten_binary_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let old = cellar(dir.path(), "0.28.0", "old");
    let started = Stamp::of(&old).unwrap();
    std::fs::write(&old, "a longer new binary").unwrap();
    assert!(replaced(&started, &old).unwrap().contains("rewritten"));
    std::fs::remove_file(&old).unwrap();
    assert!(replaced(&started, &old).unwrap().contains("is gone"));
}

#[test]
fn a_watch_checks_only_when_due() {
    let dir = tempfile::tempdir().unwrap();
    let old = cellar(dir.path(), "0.28.0", "old");
    let launched = link(dir.path(), &old);
    let mut lazy = Watch::new(launched.clone(), Duration::from_secs(3600)).unwrap();
    let mut eager = Watch::new(launched.clone(), Duration::ZERO).unwrap();
    assert_eq!(eager.poll(), None);
    let new = cellar(dir.path(), "0.29.0", "new");
    link(dir.path(), &new);
    assert_eq!(lazy.poll(), None, "not due yet");
    assert!(eager.poll().unwrap().contains("0.29.0"));
    assert_eq!(eager.launched(), launched.as_path());
    assert!(Watch::new(dir.path().join("missing"), Duration::ZERO).is_none());
}

#[test]
fn a_deferred_watch_waits_out_the_delay() {
    let dir = tempfile::tempdir().unwrap();
    let old = cellar(dir.path(), "0.28.0", "old");
    let launched = link(dir.path(), &old);
    let mut watch = Watch::new(launched, Duration::ZERO).unwrap();
    let new = cellar(dir.path(), "0.29.0", "new");
    link(dir.path(), &new);
    watch.defer(Duration::from_secs(3600));
    assert_eq!(watch.poll(), None, "deferred");
    watch.defer(Duration::ZERO);
    assert!(watch.poll().unwrap().contains("0.29.0"));
}

#[test]
fn this_process_watches_the_test_binary() {
    let launched = launched_as().unwrap();
    assert!(launched.is_absolute(), "{}", launched.display());
    let watch = Watch::this_process().unwrap();
    assert_eq!(watch.launched(), launched.as_path());
}
