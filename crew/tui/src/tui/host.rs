//! The host the TUI's actions run on: the real one, except that it is
//! never "on a terminal" (so starting a lead never runs Claude Code's trust
//! prompt in the TUI's own terminal: the lead's window shows it), its
//! notices go to the footer instead of stderr, and it leaves signals to the
//! TUI.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::ports::{GhRun, Host, Presence, SandboxRun, SandboxStarted};
use crate::relay::transcript::Turn;
use crate::system::RealHost;

/// [`RealHost`] with notices sent to the TUI.
#[derive(Debug)]
pub(crate) struct TuiHost {
    pub(crate) notes: Sender<String>,
}

impl Host for TuiHost {
    fn presences(&self) -> Vec<Presence> {
        RealHost.presences()
    }
    fn last_prompt(&self, session_id: &str) -> Option<(String, i64)> {
        RealHost.last_prompt(session_id)
    }
    fn transcript_exists(&self, session_id: &str) -> bool {
        RealHost.transcript_exists(session_id)
    }
    fn user_turn(&self, session_id: &str, prompt_id: &str) -> Option<Turn> {
        RealHost.user_turn(session_id, prompt_id)
    }
    fn last_reply(&self, session_id: &str, prompt_id: &str) -> Option<String> {
        RealHost.last_reply(session_id, prompt_id)
    }
    fn pid_alive(&self, pid: u32) -> bool {
        RealHost.pid_alive(pid)
    }
    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        log: &Path,
    ) -> Result<u32, String> {
        RealHost.spawn_detached(argv, env, log)
    }
    fn pgrep(&self, needle: &str) -> Vec<u32> {
        RealHost.pgrep(needle)
    }
    fn command_line(&self, pid: u32) -> Option<String> {
        RealHost.command_line(pid)
    }
    fn ancestors(&self) -> Vec<u32> {
        RealHost.ancestors()
    }
    fn terminate(&self, pid: u32) -> Result<(), String> {
        RealHost.terminate(pid)
    }
    fn remove_file(&self, path: &Path) {
        RealHost.remove_file(path);
    }
    fn folder_trusted(&self, real_dir: &Path) -> bool {
        RealHost.folder_trusted(real_dir)
    }
    fn notify(&self, line: &str) {
        let _ = self.notes.send(line.to_owned());
    }
    fn catch_interrupts(&self, _on: bool) {}
    fn interrupted(&self) -> bool {
        false
    }
    fn on_terminal(&self) -> bool {
        false
    }
    fn spawn_foreground(&self, argv: &[String], cwd: &Path) -> Result<(), String> {
        RealHost.spawn_foreground(argv, cwd)
    }
    fn foreground_running(&self) -> bool {
        RealHost.foreground_running()
    }
    fn end_foreground(&self, grace: Duration) {
        RealHost.end_foreground(grace);
    }
    fn claude_version(&self, claude: &Path) -> Option<String> {
        RealHost.claude_version(claude)
    }
    fn trust_folder(&self, real_dir: &Path) -> Result<(), String> {
        RealHost.trust_folder(real_dir)
    }
    fn beagle_bin(&self) -> Option<PathBuf> {
        RealHost.beagle_bin()
    }
    fn new_uuid(&self) -> String {
        RealHost.new_uuid()
    }
    fn now(&self) -> i64 {
        RealHost.now()
    }
    fn sleep(&self, duration: Duration) {
        RealHost.sleep(duration);
    }
    fn stop_sandbox(&self, id: &str) -> Result<(), String> {
        RealHost.stop_sandbox(id)
    }
    fn sandbox_plan_check(&self, plan: &Path) -> Result<(), String> {
        RealHost.sandbox_plan_check(plan)
    }
    fn sandbox_run(
        &self,
        plan: &Path,
        project: &str,
        task: &str,
    ) -> Result<SandboxStarted, String> {
        RealHost.sandbox_run(plan, project, task)
    }
    fn sandbox_resume(&self, id: &str, plan: Option<&Path>) -> Result<(), String> {
        RealHost.sandbox_resume(id, plan)
    }
    fn sandbox_state(&self, run_dir: &Path) -> Option<SandboxRun> {
        RealHost.sandbox_state(run_dir)
    }
    fn gh_logins(&self) -> Result<Vec<String>, String> {
        RealHost.gh_logins()
    }
    fn gh_user_id(&self, login: &str) -> Result<u64, String> {
        RealHost.gh_user_id(login)
    }
    fn gh_path(&self) -> Option<PathBuf> {
        RealHost.gh_path()
    }
    fn run_gh(&self, argv: &[String], capture: bool) -> Result<GhRun, String> {
        RealHost.run_gh(argv, capture)
    }
}
