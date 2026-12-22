//! Size-capped, degrade-don't-die file access for the store.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::MAX_FILE_BYTES;
use crate::error::{Error, Result};

/// The entries of `dir` that pass `keep`, sorted by path. A missing or
/// unreadable directory has none.
pub(super) fn entries(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(std::result::Result::ok)
                .map(|e| e.path())
                .filter(|p| keep(p))
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    paths
}

/// The file name of `path` as a string.
pub(super) fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reads a size-capped file. `Ok(None)` when it doesn't exist.
pub(super) fn read_capped(path: &Path) -> Result<Option<String>> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io(path, e)),
    };
    if meta.len() > MAX_FILE_BYTES {
        return Err(Error::FileTooLarge {
            path: path.to_owned(),
            size: meta.len(),
            limit: MAX_FILE_BYTES,
        });
    }
    let bytes = fs::read(path).map_err(|e| Error::io(path, e))?;
    // Invalid UTF-8 is replaced, never fatal.
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// [`read_capped`], with a missing file as empty and an error as a warning.
pub(super) fn read_text(path: &Path, warnings: &mut Vec<String>) -> String {
    match read_capped(path) {
        Ok(text) => text.unwrap_or_default(),
        Err(e) => {
            warnings.push(e.to_string());
            String::new()
        }
    }
}

pub(super) fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| Error::io(path, e))
}

/// Writes via a temp file + rename so a half-written file is never seen.
pub(super) fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    beagle_utils::fs::write_atomic(path, contents.as_bytes()).map_err(|e| Error::io(path, e))
}
