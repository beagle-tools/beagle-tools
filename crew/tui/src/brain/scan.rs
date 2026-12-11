//! The secret scan before every brain commit: `gitleaks git --staged` with
//! gitleaks' default rules plus a small crew config for what the research
//! found they miss (`crew/docs/research/brains.md`, K1: a plain
//! `password: …` line). A hit is never redacted and retried: the write is
//! refused.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one scan may take.
const SCAN_TIMEOUT: Duration = Duration::from_secs(60);

/// The exit code crew asks gitleaks to use for "found something", so it
/// can't be mistaken for an error (which exits 1).
const LEAKS_EXIT: i32 = 3;

/// `BEAGLE_CREW_GITLEAKS`: a gitleaks binary to use instead of the one on
/// PATH (tests point it at a missing file).
pub const GITLEAKS_ENV: &str = "BEAGLE_CREW_GITLEAKS";

/// How to install gitleaks, for the refusal.
pub const INSTALL_HINT: &str = "install gitleaks (macOS: `brew install gitleaks`; elsewhere: \
     https://github.com/gitleaks/gitleaks#installing) and run the write again";

/// One thing the scan found. Never the matched value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The rule's id (`aws-access-token`, `crew-password-assignment`).
    pub rule: String,
    /// The file, relative to the repo.
    pub file: String,
}

/// Scans the staged files of a repo.
pub trait Scanner {
    /// The scanner is usable; `Err` says how to get it.
    fn ready(&self) -> Result<(), String>;
    /// What the staged changes in `repo` hold. `email_allowlist`:
    /// addresses allowed through. `work`: a folder for the scan's files.
    fn scan(
        &self,
        repo: &Path,
        email_allowlist: &[String],
        work: &Path,
    ) -> Result<Vec<Hit>, String>;
}

/// The real scan.
#[derive(Debug, Clone)]
pub struct Gitleaks {
    /// The binary, when it is installed.
    pub bin: Option<PathBuf>,
}

impl Gitleaks {
    /// `$BEAGLE_CREW_GITLEAKS`, else `gitleaks` on PATH or in the usual
    /// install folders (the launchd watcher has a minimal PATH).
    pub fn detect() -> Self {
        let bin = match std::env::var_os(GITLEAKS_ENV) {
            Some(p) => Some(PathBuf::from(p)).filter(|p| p.is_file()),
            None => beagle_utils::process::which("gitleaks"),
        };
        Self { bin }
    }
}

impl Scanner for Gitleaks {
    fn ready(&self) -> Result<(), String> {
        match &self.bin {
            Some(_) => Ok(()),
            None => Err(format!(
                "gitleaks is not installed, and crew never writes a brain without a secret \
                 scan; {INSTALL_HINT}"
            )),
        }
    }

    fn scan(
        &self,
        repo: &Path,
        email_allowlist: &[String],
        work: &Path,
    ) -> Result<Vec<Hit>, String> {
        self.ready()?;
        let bin = self.bin.as_deref().unwrap_or(Path::new("gitleaks"));
        let id = uuid::Uuid::new_v4().simple().to_string();
        let config = work.join(format!("gitleaks-{id}.toml"));
        let report = work.join(format!("gitleaks-{id}.json"));
        std::fs::write(&config, config_toml(email_allowlist))
            .map_err(|e| format!("write the scan config: {e}"))?;
        let mut cmd = beagle_utils::process::command(bin);
        cmd.current_dir(repo)
            .args([
                "git",
                "--staged",
                "--redact",
                "--no-banner",
                "--log-level",
                "error",
            ])
            .arg("--exit-code")
            .arg(LEAKS_EXIT.to_string())
            .arg("--config")
            .arg(&config)
            .args(["--report-format", "json", "--report-path"])
            .arg(&report)
            .arg(".");
        let out = beagle_utils::process::output_with_timeout(&mut cmd, SCAN_TIMEOUT);
        let found = std::fs::read_to_string(&report).unwrap_or_default();
        let _ = std::fs::remove_file(&config);
        let _ = std::fs::remove_file(&report);
        let out = out.map_err(|e| format!("gitleaks: {e}"))?;
        match out.status.code() {
            Some(0) => Ok(Vec::new()),
            Some(LEAKS_EXIT) => {
                let hits = parse_report(&found);
                if hits.is_empty() {
                    // It said it found something: never let that through.
                    Ok(vec![Hit {
                        rule: "unknown".to_owned(),
                        file: String::new(),
                    }])
                } else {
                    Ok(hits)
                }
            }
            _ => Err(format!(
                "gitleaks failed: {}",
                crate::names::clean(&String::from_utf8_lossy(&out.stderr), 300)
            )),
        }
    }
}

/// The rules and files in a gitleaks JSON report (values never read).
pub fn parse_report(json: &str) -> Vec<Hit> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(json) else {
        return Vec::new();
    };
    items
        .iter()
        .map(|i| Hit {
            rule: i
                .get("RuleID")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown")
                .to_owned(),
            file: i
                .get("File")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
        .collect()
}

/// Escapes `text` for a regex.
fn regex_escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\.+*?()|[]{}^$-#&~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Crew's gitleaks config: the default rules, plus what they miss.
pub fn config_toml(email_allowlist: &[String]) -> String {
    let allowed: Vec<String> = email_allowlist
        .iter()
        .filter(|e| !e.contains("'''"))
        .map(|e| format!("'''(?i)^{}$'''", regex_escape(e.trim())))
        .collect();
    let mut text = String::from(CONFIG);
    if !allowed.is_empty() {
        let _ = write!(
            text,
            "[[rules.allowlists]]\nregexTarget = \"match\"\nregexes = [{}]\n",
            allowed.join(", ")
        );
    }
    text
}

/// The fixed part of [`config_toml`]. The email rule is last so the
/// allowlist appended after it belongs to it.
const CONFIG: &str = r#"title = "beagle crew brain scan"

[extend]
useDefault = true

[[rules]]
id = "crew-password-assignment"
description = "A password, secret, token or key written as `key: value`"
regex = '''(?i)\b(?:password|passwd|pwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|client[_-]?secret)\b["'`]?\s*[:=]\s*["'`]?([^\s"'`<>{}$\[\]]{6,})'''
secretGroup = 1
keywords = ["password", "passwd", "pwd", "secret", "token", "key"]

[[rules]]
id = "crew-url-credentials"
description = "A URL carrying a user and password"
regex = '''[a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@]+:([^/\s@]+)@'''
secretGroup = 1
keywords = ["://"]

[[rules]]
id = "crew-private-key"
description = "A private key block"
regex = '''-----BEGIN[ A-Z0-9_-]*PRIVATE KEY-----'''
keywords = ["-----begin"]

[[rules]]
id = "crew-email"
description = "An email address not in [brain_scan] email_allowlist"
regex = '''[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}'''
keywords = ["@"]
"#;
