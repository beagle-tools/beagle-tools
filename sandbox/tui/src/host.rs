//! Host-user mode: podman, its machine and the images belong to a
//! separate standard macOS user (`beaglesbx` by default), not to the
//! person running `beagle`, so a runtime bug or a mis-mount can't reach
//! their home (`sandbox/deploy/host-user/setup.sh` creates the user).
//!
//! ```text
//! beagle (you) ──▶ image::System ──▶ /usr/bin/sudo -n -H -u beaglesbx -- podman …
//!      │                                   (one sudoers rule: that binary, that user)
//!      └─ run folders ──▶ /Users/Shared/beagle-sandbox/runs/<id>/   (group beaglesbx,
//!                         the only host path the machine can see)   inherited ACL)
//! ```
//!
//! Off by default. On when the root-owned [`CONFIG`] exists (setup.sh
//! writes it) or `BEAGLE_SANDBOX_HOST_USER=<user>`; `=off` forces it off.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

#[cfg(test)]
mod tests;

/// The switch: a user name turns host-user mode on, `off` turns it off.
pub(crate) const ENV: &str = "BEAGLE_SANDBOX_HOST_USER";

/// Written by setup.sh, owned by root, so the host user can't redirect
/// the runner.
pub(crate) const CONFIG: &str = "/etc/beagle/sandbox-host-user.toml";

/// The folder both users reach; the machine shares only this.
pub(crate) const SHARED: &str = "/Users/Shared/beagle-sandbox";

/// Homebrew's podman; the sudoers rule names this exact path.
pub(crate) const PODMAN: &str = "/opt/homebrew/bin/podman";

/// Absolute, so `PATH` can't swap it.
const SUDO: &str = "/usr/bin/sudo";

/// The environment names that cross sudo (its `env_keep`, set by
/// setup.sh: keep the two in step). A trailing `*` is a prefix.
pub(crate) const KEPT_ENV: &[&str] = &["CLAUDE_CODE_OAUTH_TOKEN", "GH_*", "GIT_*", "AWS_*"];

/// Who runs podman.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The current user, as before.
    Me,
    /// Another macOS user, through sudo.
    User(HostUser),
    /// The config or the switch is wrong: podman calls fail with this.
    Invalid(String),
}

/// Host-user mode's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostUser {
    /// The macOS user podman runs as.
    pub user: String,
    /// The podman binary (the sudoers rule's path).
    pub podman: PathBuf,
    /// The shared folder: `runs/` and `tmp/` live in it.
    pub shared: PathBuf,
    /// Where the mode came from, for `doctor`.
    pub from: String,
}

/// [`CONFIG`]'s fields.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    user: String,
    podman: Option<PathBuf>,
    shared: Option<PathBuf>,
}

impl Mode {
    /// The mode from the switch's value and the config's text (`None`
    /// when either is absent). Pure, for tests.
    pub(crate) fn detect(switch: Option<&str>, config: Option<&str>) -> Self {
        let parsed = config.map(|text| {
            toml::from_str::<Config>(text).map_err(|e| format!("{CONFIG}: {}", e.message()))
        });
        let (user, from) = match (switch.map(str::trim), &parsed) {
            (Some("off" | "0" | ""), _) | (None, None) => return Self::Me,
            (Some(name), _) => (name.to_owned(), format!("{ENV}={name}")),
            (None, Some(Ok(c))) => (c.user.clone(), CONFIG.to_owned()),
            (None, Some(Err(e))) => return Self::Invalid(e.clone()),
        };
        if !valid_user(&user) {
            return Self::Invalid(format!("`{user}` ({from}) is not a macOS user name"));
        }
        let c = parsed.and_then(Result::ok).filter(|c| c.user == user);
        let podman = c.as_ref().and_then(|c| c.podman.clone());
        let shared = c.and_then(|c| c.shared);
        let podman = podman.unwrap_or_else(|| PODMAN.into());
        let shared = shared.unwrap_or_else(|| SHARED.into());
        if !podman.is_absolute() || !shared.is_absolute() {
            return Self::Invalid(format!("{CONFIG}: `podman` and `shared` must be absolute"));
        }
        Self::User(HostUser {
            user,
            podman,
            shared,
            from,
        })
    }

    /// The folder every run folder is in.
    pub(crate) fn runs_root(&self, home: &Path) -> PathBuf {
        match self {
            Self::User(h) => h.runs(),
            Self::Me | Self::Invalid(_) => home.join(".local/state/beagle/sandbox"),
        }
    }

    /// `program args` as it is really spawned: podman through sudo in
    /// host-user mode, anything else as is. `Err` in an invalid mode, or
    /// when `env` names a variable sudo would drop.
    pub(crate) fn command(
        &self,
        program: &str,
        args: &[OsString],
        env: &[(String, String)],
    ) -> io::Result<Wrapped> {
        let same = || Wrapped {
            program: program.into(),
            args: args.to_vec(),
            via_sudo: false,
        };
        if program != "podman" {
            return Ok(same());
        }
        let h = match self {
            Self::Me => return Ok(same()),
            Self::Invalid(why) => return Err(io::Error::other(format!("host user: {why}"))),
            Self::User(h) => h,
        };
        if let Some((name, _)) = env.iter().find(|(n, _)| !kept(n)) {
            return Err(io::Error::other(format!(
                "host user: sudo drops `{name}`; add it to env_keep in setup.sh and host::KEPT_ENV"
            )));
        }
        let mut wrapped: Vec<OsString> = ["-n", "-H", "-u", &h.user, "--"]
            .iter()
            .map(OsString::from)
            .collect();
        wrapped.push(h.podman.clone().into_os_string());
        wrapped.extend_from_slice(args);
        Ok(Wrapped {
            program: SUDO.into(),
            args: wrapped,
            via_sudo: true,
        })
    }

    /// The folder build contexts go in (`None`: the system temp dir). The
    /// podman client reads them, so in host-user mode they must be
    /// somewhere the host user can read.
    pub(crate) fn build_parent(&self) -> Option<PathBuf> {
        match self {
            Self::User(h) => Some(h.shared.join("tmp")),
            Self::Me | Self::Invalid(_) => None,
        }
    }

    /// `doctor`'s line: who runs podman.
    pub(crate) fn describe(&self, me: &str) -> (bool, String) {
        match self {
            Self::Me => (
                true,
                format!("runtime user: {me} (host-user mode off; see sandbox/deploy/host-user/)"),
            ),
            Self::User(h) => (
                true,
                format!(
                    "runtime user: {} via sudo (from {}); run folders in {}",
                    h.user,
                    h.from,
                    h.runs().display()
                ),
            ),
            Self::Invalid(why) => (false, format!("runtime user: {why}")),
        }
    }
}

impl HostUser {
    /// `<shared>/runs`.
    pub(crate) fn runs(&self) -> PathBuf {
        self.shared.join("runs")
    }
}

/// A command ready to spawn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Wrapped {
    pub program: String,
    pub args: Vec<OsString>,
    /// Through sudo: SIGKILL wouldn't reach podman, so stop it with SIGTERM.
    pub via_sudo: bool,
}

/// Whether sudo keeps `name` ([`KEPT_ENV`]).
pub(crate) fn kept(name: &str) -> bool {
    KEPT_ENV.iter().any(|k| match k.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == *k,
    })
}

/// A macOS short name: lowercase letters, digits, `_` and `-`, starting
/// with a letter or `_`, at most 32.
fn valid_user(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// This process's mode, read once. Unit tests always get [`Mode::Me`], so
/// a Mac set up for host-user mode doesn't change what they touch.
pub(crate) fn active() -> &'static Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    MODE.get_or_init(|| {
        if cfg!(test) {
            return Mode::Me;
        }
        let switch = std::env::var(ENV).ok();
        let config = std::fs::read_to_string(CONFIG).ok();
        Mode::detect(switch.as_deref(), config.as_deref())
    })
}

/// The folder every run folder is in, for this process.
pub(crate) fn runs_root(home: &Path) -> PathBuf {
    active().runs_root(home)
}

/// A temp build context the podman client can read.
pub(crate) fn build_dir(prefix: &str) -> io::Result<tempfile::TempDir> {
    let mut b = tempfile::Builder::new();
    b.prefix(prefix);
    match active().build_parent() {
        Some(parent) => {
            std::fs::create_dir_all(&parent)?;
            b.tempdir_in(parent)
        }
        None => b.tempdir(),
    }
}

/// `doctor`'s host-user lines, `(good, required, text)`: who runs podman
/// and, in host-user mode, that the run folders are writable and the
/// machine (when `running`) can't list `home`.
pub(crate) fn doctor_lines(
    mode: &Mode,
    rt: &mut dyn crate::image::Runtime,
    home: &Path,
    running: bool,
) -> Vec<(bool, bool, String)> {
    let me = home
        .file_name()
        .map_or_else(|| "you".to_owned(), |n| n.to_string_lossy().into_owned());
    let (good, text) = mode.describe(&me);
    let mut lines = vec![(good, true, text)];
    let Mode::User(h) = mode else {
        return lines;
    };
    let runs = h.runs();
    lines.push(match tempfile::tempfile_in(&runs) {
        Ok(_) => (
            true,
            true,
            format!("run folders writable: {}", runs.display()),
        ),
        Err(e) => (
            false,
            true,
            format!(
                "can't write {}: {e} (run setup.sh; after it, log out and in so group {} applies)",
                runs.display(),
                h.user
            ),
        ),
    });
    if !running {
        lines.push((
            false,
            false,
            format!(
                "start the machine to check it can't read {}",
                home.display()
            ),
        ));
        return lines;
    }
    let ls = ["machine", "ssh", "--", "ls"]
        .iter()
        .map(OsString::from)
        .chain([home.as_os_str().to_owned()])
        .collect::<Vec<_>>();
    lines.push(match rt.output("podman", &ls) {
        Ok((Some(0), _)) => (
            false,
            true,
            format!(
                "the machine can read {}: re-create it with only {} shared (setup.sh)",
                home.display(),
                h.shared.display()
            ),
        ),
        _ => (
            true,
            true,
            format!("the machine can't read {}", home.display()),
        ),
    });
    lines
}
