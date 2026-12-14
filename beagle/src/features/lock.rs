//! `features.lock`: one switch at a time, from the CLI or (through it)
//! the phone. The second waits, then reads what the first wrote.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// A held lock on `<state_dir>/features.lock`; released when dropped or
/// when the process dies (it is an `flock`).
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

/// Takes the lock in `state_dir` (created if missing), waiting for any
/// other holder.
///
/// # Errors
/// Creating the directory, opening the file or locking it failed.
pub fn take(state_dir: &Path) -> io::Result<Lock> {
    std::fs::create_dir_all(state_dir)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_dir.join("features.lock"))?;
    file.lock()?;
    Ok(Lock { _file: file })
}
