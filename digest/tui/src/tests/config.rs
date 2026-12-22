#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;
use std::path::Path;

#[test]
fn root_order_is_flag_env_config_then_the_data_dir() {
    let cfg = Config {
        root: Some("/from/config".to_owned()),
    };
    let data = Some(Path::new("/data"));
    let r = |f, e, c: &Config| resolve_root(f, e, c, data).unwrap();
    assert_eq!(r(Some("/flag"), Some("/env"), &cfg), Path::new("/flag"));
    assert_eq!(r(None, Some("/env"), &cfg), Path::new("/env"));
    assert_eq!(r(None, None, &cfg), Path::new("/from/config"));
    assert_eq!(
        r(None, None, &Config::default()),
        Path::new("/data/beagle/digest")
    );
    assert!(resolve_root(None, None, &Config::default(), None).is_none());
}

#[test]
fn names_follow_the_tool() {
    assert_eq!(DIRS.env_var(), "BEAGLE_DIGEST_ROOT");
    assert_eq!(
        DIRS.config_path_in(Path::new("/c")),
        Path::new("/c/beagle/digest.toml")
    );
}

#[test]
fn the_config_file_rejects_unknown_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("digest.toml");
    std::fs::write(&path, "root = \"~/digests\"\n").unwrap();
    assert_eq!(
        beagle_tui::config::load_toml::<Config>(&path)
            .unwrap()
            .root
            .as_deref(),
        Some("~/digests")
    );
    std::fs::write(&path, "rot = 1\n").unwrap();
    assert!(beagle_tui::config::load_toml::<Config>(&path).is_err());
}
