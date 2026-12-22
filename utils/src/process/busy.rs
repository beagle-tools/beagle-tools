//! Starting a child whose executable is "busy" (`ETXTBSY`), retried.
//!
//! On Linux, `exec` fails with `ETXTBSY` while any process holds the file
//! open for writing: often a write fd that a concurrently forked child
//! inherited from whoever just wrote it (an install, an upgrade, or a
//! test's fake `gh` or `claude`). It clears in milliseconds, so every
//! bounded spawn in [`super::timeout`] retries it a few times.

use std::io;
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

/// How many times a spawn that hit [`text_file_busy`] is retried (sleeping
/// 10, 20, … 50 ms: 150 ms in all).
const BUSY_RETRIES: u32 = 5;

/// [`Command::spawn`], retried while the executable is busy.
pub(super) fn spawn(cmd: &mut Command) -> io::Result<Child> {
    let mut retries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if text_file_busy(&e) && retries < BUSY_RETRIES => {
                retries += 1;
                thread::sleep(Duration::from_millis(10 * u64::from(retries)));
            }
            result => return result,
        }
    }
}

/// `ETXTBSY`, matched by errno (26 on Linux, macOS and the BSDs) because
/// `io::ErrorKind::ExecutableFileBusy` is newer than our MSRV.
pub fn text_file_busy(e: &io::Error) -> bool {
    cfg!(unix) && e.raw_os_error() == Some(26)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // a broken fixture should fail loudly
mod tests {
    use super::*;

    #[test]
    fn only_etxtbsy_counts_as_busy() {
        assert_eq!(
            text_file_busy(&io::Error::from_raw_os_error(26)),
            cfg!(unix)
        );
        assert!(!text_file_busy(&io::Error::from(io::ErrorKind::NotFound)));
        assert!(!text_file_busy(&io::Error::from_raw_os_error(2)));
    }

    /// Linux refuses to exec a file open for writing; once the writer
    /// closes it (here after 30 ms), the retried spawn goes through.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_binary_held_open_for_writing_runs_once_it_is_closed() {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o755)
            .open(&path)
            .unwrap();
        file.write_all(b"#!/bin/sh\nexit 0\n").unwrap();
        file.flush().unwrap();
        let held = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            drop(file);
        });
        let status = spawn(&mut Command::new(&path)).unwrap().wait().unwrap();
        assert!(status.success());
        held.join().unwrap();
    }
}
