//! The real [`Host`]: each step runs the tool's own command in a child
//! `beagle`, so its output is captured (stdout stays clean for `--json`)
//! and it does exactly what typing the command does.

use std::process::Command;
use std::time::Duration;

use super::gate::STEP_ENV;
use super::steps::Host;

/// How long one tool command may take (launchctl and systemctl calls
/// inside have their own, shorter, limits).
const TIMEOUT: Duration = Duration::from_secs(120);

/// Runs `<this beagle> <tool> <args>`.
#[derive(Debug, Default)]
pub struct Child;

impl Host for Child {
    fn run(&mut self, tool: &str, args: &[&str]) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("this beagle's path: {e}"))?;
        let mut cmd = Command::new(exe);
        // The gate lets a switch's own steps through even when the file
        // already says off (`beagle features sync`).
        cmd.arg(tool).args(args).env(STEP_ENV, "1");
        let out = beagle_utils::process::output_with_timeout(&mut cmd, TIMEOUT)
            .map_err(|e| format!("beagle {tool} {}: {e}", args.join(" ")))?;
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_owned();
        let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
        if out.status.success() {
            Ok(last_line(&stdout).unwrap_or("done").to_owned())
        } else {
            Err(last_line(&stderr)
                .or(last_line(&stdout))
                .unwrap_or("failed")
                .to_owned())
        }
    }
}

fn last_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).rfind(|l| !l.is_empty())
}
