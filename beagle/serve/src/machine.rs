//! This Mac's identity for the phone (`docs/multi-mac.md`, 2): a random id
//! made once and kept in serve's state directory, and the Mac's name.
//!
//! The id is not the hardware UUID: nothing that identifies the Mac outside
//! beagle. `/v1/version` reports both ([`Machine::json`]), and every push
//! payload carries the id with a label (`beagle.machine`), so a phone paired
//! with several Macs knows which one is talking.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::error::{Error, Result};
use crate::push::devices::device_id;

/// The id's file in serve's state directory (next to `devices.json`).
pub const FILE: &str = "machine-id";

/// The host when neither the computer name nor the host name is known.
pub const DEFAULT_HOST: &str = "Mac";

/// How long each name lookup (`scutil`, `hostname`) may take.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

/// This Mac, as the phone sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// A random UUID (lowercase), made once and kept in [`FILE`].
    pub id: String,
    /// The Mac's computer name ("Studio"), else its host name.
    pub host: String,
}

impl Machine {
    /// `{"id", "host"}`, as `/v1/version` serves it.
    #[must_use]
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "host": self.host })
    }
}

/// The machine whose id is kept in `dir`, named `host`. A missing or
/// malformed id file gets a new id, written atomically with mode `0600`.
///
/// # Errors
/// [`Error::Io`] when the file can't be read or written.
pub fn load_from(dir: &Path, host: &str) -> Result<Machine> {
    let path = dir.join(FILE);
    let saved = beagle_utils::fs::read_optional(&path).map_err(Error::io(&path))?;
    let id = if let Some(id) = saved.as_deref().and_then(|text| device_id(text.trim())) {
        id
    } else {
        std::fs::create_dir_all(dir).map_err(Error::io(dir))?;
        let id = crate::push::random_uuid();
        beagle_utils::fs::write_atomic_with_mode(&path, format!("{id}\n").as_bytes(), 0o600)
            .map_err(Error::io(&path))?;
        id
    };
    Ok(Machine {
        id,
        host: host.to_owned(),
    })
}

/// This Mac: the id in serve's state directory, named by [`host_name`].
///
/// # Errors
/// As [`load_from`], or [`Error::NoConfigDir`] without a home directory.
pub fn load() -> Result<Machine> {
    load_from(&crate::push::state_dir()?, &host_name())
}

/// [`load`] at server start, shared by the router and the push sender. A
/// failure is logged and leaves the server without a machine; it never
/// stops serving.
#[must_use]
pub fn startup() -> Option<Arc<Machine>> {
    match load() {
        Ok(machine) => {
            eprintln!("beagle serve:   machine: {} ({})", machine.host, machine.id);
            Some(Arc::new(machine))
        }
        Err(e) => {
            eprintln!(
                "beagle serve:   machine: none, pushes and /v1/version won't name this Mac: {e}"
            );
            None
        }
    }
}

/// The Mac's name: its computer name (`scutil --get ComputerName`), else
/// its host name (`hostname -s`), else [`DEFAULT_HOST`].
#[must_use]
pub fn host_name() -> String {
    pick_host(
        command_output("scutil", &["--get", "ComputerName"]),
        command_output("hostname", &["-s"]),
    )
}

/// The first of `computer` and `host` that is not blank, trimmed, else
/// [`DEFAULT_HOST`].
#[must_use]
pub fn pick_host(computer: Option<String>, host: Option<String>) -> String {
    [computer, host]
        .into_iter()
        .flatten()
        .map(|name| name.trim().to_owned())
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| DEFAULT_HOST.to_owned())
}

/// `program args…`'s standard output when it runs and succeeds in time.
fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = beagle_utils::process::output_with_timeout(
        Command::new(program).args(args),
        LOOKUP_TIMEOUT,
    )
    .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
#[path = "tests/machine.rs"]
mod tests;
