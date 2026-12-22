//! The fake [`Host`] over [`World`](super::World).

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::FakeHost;
use crate::ports::{GhRun, Host, Presence, SandboxRun, SandboxStarted};
use crate::relay::transcript::Turn;

impl Host for FakeHost<'_> {
    fn presences(&self) -> Vec<Presence> {
        self.0.borrow().presences.clone()
    }

    fn last_prompt(&self, session_id: &str) -> Option<(String, i64)> {
        let w = self.0.borrow();
        w.history
            .iter()
            .rev()
            .find(|(s, _, _)| s == session_id)
            .map(|(_, text, at)| (text.clone(), *at))
    }

    fn user_turn(&self, session_id: &str, prompt_id: &str) -> Option<Turn> {
        let w = self.0.borrow();
        let typed = w
            .user_turns
            .iter()
            .find(|(s, p, _)| s == session_id && p == prompt_id)
            .map(|(_, _, text)| Turn::Typed(text.clone()));
        typed.or_else(|| {
            let lines: Vec<&str> = w
                .transcript_lines
                .iter()
                .filter(|(s, _)| s == session_id)
                .map(|(_, l)| l.as_str())
                .collect();
            crate::relay::transcript::user_turn_in(&lines.join("\n"), prompt_id)
        })
    }

    fn last_reply(&self, session_id: &str, _prompt_id: &str) -> Option<String> {
        self.0
            .borrow()
            .replies
            .iter()
            .rev()
            .find(|(s, _)| s == session_id)
            .map(|(_, text)| text.clone())
    }

    fn transcript_exists(&self, session_id: &str) -> bool {
        !self
            .0
            .borrow()
            .no_transcript
            .iter()
            .any(|s| s == session_id)
    }

    fn pid_alive(&self, pid: u32) -> bool {
        self.0.borrow().alive(pid)
    }

    fn pgrep(&self, needle: &str) -> Vec<u32> {
        let w = self.0.borrow();
        w.procs
            .iter()
            .filter(|(_, p)| p.alive && p.argv.contains(needle))
            .map(|(pid, _)| *pid)
            .collect()
    }

    fn command_line(&self, pid: u32) -> Option<String> {
        let w = self.0.borrow();
        w.procs
            .get(&pid)
            .filter(|p| p.alive)
            .map(|p| p.argv.clone())
    }

    fn ancestors(&self) -> Vec<u32> {
        self.0.borrow().ancestors.clone()
    }

    fn terminate(&self, pid: u32) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        w.terminated.push(pid);
        if !w.ignores_term {
            w.exit(pid);
        }
        Ok(())
    }

    fn remove_file(&self, path: &Path) {
        self.0.borrow_mut().presences.retain(|p| p.file != path);
    }

    fn folder_trusted(&self, _real_dir: &Path) -> bool {
        !self.0.borrow().untrusted
    }

    fn trust_folder(&self, real_dir: &Path) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        w.trusted_by_crew.push(real_dir.to_path_buf());
        if !w.trust_write_lost {
            w.untrusted = false;
        }
        Ok(())
    }

    fn beagle_bin(&self) -> Option<PathBuf> {
        self.0.borrow().beagle_bin.clone()
    }

    fn notify(&self, line: &str) {
        self.0.borrow_mut().notices.push(line.to_owned());
    }

    fn catch_interrupts(&self, on: bool) {
        self.0.borrow_mut().catch(on);
    }

    fn interrupted(&self) -> bool {
        self.0.borrow().interrupted
    }

    fn on_terminal(&self) -> bool {
        self.0.borrow().tty
    }

    fn spawn_foreground(&self, argv: &[String], cwd: &Path) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        if w.foreground.is_some() {
            return Err("a foreground program is already running".to_owned());
        }
        let pid = w.spawn(&argv.join(" "));
        w.foreground = Some(pid);
        w.foreground_runs.push((argv.to_vec(), cwd.to_path_buf()));
        Ok(())
    }

    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        _log: &Path,
    ) -> Result<u32, String> {
        let mut w = self.0.borrow_mut();
        if let Some(e) = &w.detached_fails {
            return Err(e.clone());
        }
        let pid = w.spawn(&argv.join(" "));
        w.detached.push((argv.to_vec(), env.to_vec()));
        Ok(pid)
    }

    fn foreground_running(&self) -> bool {
        let w = self.0.borrow();
        w.foreground.is_some_and(|pid| w.alive(pid))
    }

    fn end_foreground(&self, _grace: Duration) {
        let mut w = self.0.borrow_mut();
        let Some(pid) = w.foreground.take() else {
            return;
        };
        if w.alive(pid) {
            w.terminated.push(pid);
            if w.ignores_term {
                w.kill9(pid);
            } else {
                w.term(pid);
            }
        }
        w.terminal_restored += 1;
    }

    fn claude_version(&self, _claude: &Path) -> Option<String> {
        Some("2.1.306".to_owned())
    }

    fn new_uuid(&self) -> String {
        let mut w = self.0.borrow_mut();
        w.next += 1;
        format!("00000000-0000-4000-8000-{:012}", w.next)
    }

    fn now(&self) -> i64 {
        self.0.borrow().clock
    }

    fn sleep(&self, duration: Duration) {
        let secs = i64::try_from(duration.as_secs()).unwrap_or(1).max(1);
        let mut w = self.0.borrow_mut();
        w.clock += secs;
        w.tick_user();
    }

    fn stop_sandbox(&self, id: &str) -> Result<(), String> {
        self.0.borrow_mut().sandboxes_stopped.push(id.to_owned());
        Ok(())
    }

    fn sandbox_plan_check(&self, _plan: &Path) -> Result<(), String> {
        match &self.0.borrow().plan_problems {
            Some(p) => Err(p.clone()),
            None => Ok(()),
        }
    }

    fn sandbox_run(
        &self,
        plan: &Path,
        project: &str,
        task: &str,
    ) -> Result<SandboxStarted, String> {
        let text = std::fs::read_to_string(plan).map_err(|e| e.to_string())?;
        let mut w = self.0.borrow_mut();
        if let Some(e) = &w.sandbox_fails {
            return Err(e.clone());
        }
        w.sandbox_runs
            .push((text, project.to_owned(), task.to_owned()));
        let id = format!("run-{}", w.sandbox_runs.len());
        let run_dir = PathBuf::from(format!("/runs/{id}"));
        w.sandbox_states.insert(
            run_dir.clone(),
            SandboxRun {
                status: "running".to_owned(),
                attempt: 1,
                pid: 1,
                ..SandboxRun::default()
            },
        );
        Ok(SandboxStarted { id, run_dir })
    }

    fn sandbox_resume(&self, id: &str, plan: Option<&Path>) -> Result<(), String> {
        let text = plan
            .map(std::fs::read_to_string)
            .transpose()
            .map_err(|e| e.to_string())?;
        let mut w = self.0.borrow_mut();
        if let Some(e) = &w.sandbox_fails {
            return Err(e.clone());
        }
        w.sandbox_resumes.push((id.to_owned(), text));
        let run = w
            .sandbox_states
            .entry(PathBuf::from(format!("/runs/{id}")))
            .or_default();
        run.attempt += 1;
        "running".clone_into(&mut run.status);
        run.stop_reason = None;
        run.detail = None;
        Ok(())
    }

    fn sandbox_state(&self, run_dir: &Path) -> Option<SandboxRun> {
        self.0.borrow().sandbox_states.get(run_dir).cloned()
    }

    fn gh_logins(&self) -> Result<Vec<String>, String> {
        Ok(self.0.borrow().gh_logins.clone())
    }

    fn gh_user_id(&self, login: &str) -> Result<u64, String> {
        let mut w = self.0.borrow_mut();
        w.gh_id_lookups.push(login.to_owned());
        w.gh_ids
            .get(login)
            .copied()
            .ok_or_else(|| format!("gh api users/{login}: HTTP 404"))
    }

    fn gh_path(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/opt/fake/bin/gh"))
    }

    fn run_gh(&self, argv: &[String], capture: bool) -> Result<GhRun, String> {
        let mut w = self.0.borrow_mut();
        w.gh_runs.push(argv.to_vec());
        if !capture {
            return Ok(GhRun {
                code: w.gh_exit,
                ..GhRun::default()
            });
        }
        // The watcher's PR check: `pr view <n>`.
        if let Some(i) = argv.windows(2).position(|w| w[0] == "pr" && w[1] == "view") {
            let pr = argv.get(i + 2).and_then(|n| n.parse::<u64>().ok());
            return Ok(match pr.and_then(|n| w.gh_prs.get(&n)) {
                Some(json) => GhRun {
                    stdout: json.clone(),
                    ..GhRun::default()
                },
                None => GhRun {
                    code: 1,
                    stderr: "no pull requests found\n".to_owned(),
                    ..GhRun::default()
                },
            });
        }
        // The thread lookup: its `-f id=<thread>` names the thread.
        let thread = argv.iter().find_map(|a| a.strip_prefix("id="));
        let repo = thread.and_then(|t| w.gh_threads.get(t)).cloned();
        Ok(GhRun {
            stdout: repo.map(|r| format!("{r}\n")).unwrap_or_default(),
            ..GhRun::default()
        })
    }
}
