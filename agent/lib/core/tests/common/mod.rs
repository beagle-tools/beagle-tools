//! Runs the `examples/*` scripts the way agentd does: `sh <script>` with a
//! run's environment, fake tools first on PATH, and a fresh data dir and
//! `$AGENTD_DB` per run.

#![allow(clippy::unwrap_used, dead_code)]

pub mod pr_review;

use std::path::{Path, PathBuf};
use std::process::Command;

/// `agent/examples`.
pub fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// `agent/examples/baseline`.
pub fn baseline() -> PathBuf {
    examples().join("baseline")
}

/// A scratch area for one test: `bin/` (fakes, first on PATH), `db` (the
/// job's `$AGENTD_DB`, kept across runs) and one data dir per run.
#[derive(Debug)]
pub struct Rig {
    pub dir: tempfile::TempDir,
    pub env: Vec<(String, String)>,
    runs: usize,
    /// What follows `bin/` on PATH: the test's own PATH, or after
    /// [`Rig::isolate`] only `sys/`.
    rest_of_path: String,
}

/// What one run left behind.
#[derive(Debug)]
pub struct Outcome {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// `notify.txt`, if the run wrote one.
    pub notify: Option<String>,
    pub data: PathBuf,
}

impl Rig {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        Self {
            dir,
            env: Vec::new(),
            runs: 0,
            rest_of_path: std::env::var("PATH").unwrap(),
        }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Writes an executable `bin/<name>`.
    pub fn fake(&self, name: &str, body: &str) {
        let path = self.path().join("bin").join(name);
        std::fs::write(&path, body).unwrap();
        make_executable(&path);
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.env.push((key.to_owned(), value.into()));
    }

    /// Leaves only `bin/` and `sys/` on PATH, `sys/` holding links to just
    /// these system `tools`, so a tool the machine has (gh, beagle) can be
    /// made missing.
    pub fn isolate(&mut self, tools: &[&str]) {
        let sys = self.path().join("sys");
        std::fs::create_dir_all(&sys).unwrap();
        for tool in tools {
            let found = std::env::split_paths(&self.rest_of_path)
                .map(|dir| dir.join(tool))
                .find(|p| p.is_file())
                .unwrap();
            std::os::unix::fs::symlink(found, sys.join(tool)).unwrap();
        }
        self.rest_of_path = sys.display().to_string();
    }

    /// Runs `scripts/<script>` as agent `baseline/<agent>`.
    pub fn run(&mut self, script: &str, agent: &str) -> Outcome {
        self.run_in("baseline", script, agent)
    }

    /// Runs `examples/<project>/scripts/<script>` as agent `<project>/<agent>`.
    pub fn run_in(&mut self, project: &str, script: &str, agent: &str) -> Outcome {
        self.runs += 1;
        let data = self.path().join(format!("data-{}", self.runs));
        std::fs::create_dir_all(&data).unwrap();
        let path = format!(
            "{}:{}",
            self.path().join("bin").display(),
            self.rest_of_path
        );
        let out = Command::new("/bin/sh")
            .arg(examples().join(project).join("scripts").join(script))
            .env("PATH", path)
            .env("HOME", self.path())
            .env("AGENTD_PROJECT", project)
            .env("AGENTD_AGENT", agent)
            .env("AGENTD_RUN_ID", format!("{agent}-{}", self.runs))
            .env("AGENTD_DATA_DIR", &data)
            .env("AGENTD_DB", self.path().join("db"))
            .env("AGENTD_STATE_DIR", self.path().join("state"))
            .envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .output()
            .unwrap();
        Outcome {
            ok: out.status.success(),
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            notify: std::fs::read_to_string(data.join("notify.txt")).ok(),
            data,
        }
    }
}

pub fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs git in `dir` with a fixed identity, panicking on failure.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "me@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "me@example.com")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}
