//! `features.toml` edge cases: unreadable and oversized files, settings it
//! doesn't own, and why a save failed.

// Tests fail loudly on setup errors; unwrap is the clearest way to do that.
#![allow(clippy::unwrap_used)]

use std::error::Error as _;

use super::*;

fn scout() -> &'static Feature {
    find("scout").unwrap()
}

#[test]
fn a_file_that_cant_be_read_is_broken_and_names_itself() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("not-a-dir");
    std::fs::write(&blocker, "").unwrap();
    let path = blocker.join("features.toml");
    let s = Switches::load(&path);
    assert!(s.is_broken());
    assert!(s.problems()[0].starts_with(&format!("{} can't be read (", path.display())));
    assert!(s.is_on("scout"));
}

#[test]
fn a_file_over_the_cap_is_broken() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("features.toml");
    std::fs::write(&path, "#".repeat(64 * 1024 + 1)).unwrap();
    let s = Switches::load(&path);
    assert!(s.is_broken());
    assert!(
        s.problems()[0].contains("65537 bytes is more than the 65536 allowed"),
        "{:?}",
        s.problems()
    );
}

#[test]
fn other_settings_warn_and_survive_a_write() {
    let mut s = Switches::parse("theme = \"dark\"\n[features]\n");
    assert_eq!(
        s.problems(),
        ["features.toml: `theme` is not a setting; ignored"]
    );
    s.set(scout(), false);
    let text = s.render().unwrap();
    assert!(text.contains("theme = \"dark\""), "{text}");
    assert!(text.contains("scout = false"), "{text}");
}

#[test]
fn a_features_value_that_is_not_a_table_is_left_alone() {
    let mut s = Switches::parse("features = 3\n");
    assert!(s.is_broken());
    s.set(scout(), false);
    assert!(s.is_on("scout"));
    assert!(s.render().unwrap().contains("features = 3"));
}

#[test]
fn a_save_that_cant_write_says_where_and_why() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("file");
    std::fs::write(&blocker, "").unwrap();
    let path = blocker.join("beagle/features.toml");
    let err = Switches::default().save(&path).unwrap_err();
    assert!(
        matches!(&err, SaveError::Io { path: p, .. } if *p == path),
        "{err:?}"
    );
    assert!(err
        .to_string()
        .starts_with(&format!("could not write {}: ", path.display())));
    assert!(err.source().is_some());

    let ok = dir.path().join("cfg/features.toml");
    Switches::default().save(&ok).unwrap();
    assert!(std::fs::read_to_string(&ok).unwrap().contains("[features]"));
}

#[test]
fn a_broken_file_refuses_to_save_and_says_so() {
    let err = Switches::parse("features = 3\n")
        .save(Path::new("/cfg/features.toml"))
        .unwrap_err();
    assert!(
        err.to_string()
            .ends_with("Fix or remove /cfg/features.toml first; nothing was changed"),
        "{err}"
    );
    assert!(err.source().is_none());
}
