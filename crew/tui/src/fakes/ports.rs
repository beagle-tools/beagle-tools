//! The fake ports over [`World`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{flag, Window, World};
use crate::ports::{
    Created, Exit, Host, Presence, Rex, SandboxRun, SandboxStarted, Scout, ScoutProject, ScoutRow,
    WindowSpec,
};
use crate::state::StateDir;

/// [`Rex`] over the world.
#[derive(Debug)]
pub struct FakeRex<'a>(pub &'a RefCell<World>);
/// [`Host`] over the world.
#[derive(Debug)]
pub struct FakeHost<'a>(pub &'a RefCell<World>);
/// [`Scout`] over the world's `projects` and `rows`.
#[derive(Debug)]
pub struct FakeScout<'a>(pub &'a RefCell<World>);

impl Rex for FakeRex<'_> {
    fn find_session(&self, label: &str) -> Result<Option<String>, String> {
        let w = self.0.borrow();
        Ok(w.sessions
            .iter()
            .find(|(_, l)| l == label)
            .map(|(id, _)| id.clone()))
    }

    fn new_session_with(
        &self,
        label: &str,
        spec: &WindowSpec,
    ) -> Result<(String, Created), String> {
        let id = {
            let mut w = self.0.borrow_mut();
            let id = w.id("session");
            w.sessions.push((id.clone(), label.to_owned()));
            id
        };
        let mut spec = spec.clone();
        spec.session.clone_from(&id);
        Ok((id, self.new_window(&spec)?))
    }

    fn new_window(&self, spec: &WindowSpec) -> Result<Created, String> {
        let mut w = self.0.borrow_mut();
        let (window, block) = (w.id("window"), w.id("block"));
        if !w.claude_fails {
            let pid = w.spawn(&spec.argv.join(" "));
            let session_id = flag(&spec.argv, "--session-id")
                .or_else(|| flag(&spec.argv, "--resume"))
                .unwrap_or_default()
                .to_owned();
            let presence = Presence {
                pid,
                session_id,
                name: flag(&spec.argv, "--name").map(str::to_owned),
                cwd: Some(spec.cwd.display().to_string()),
                file: PathBuf::from(format!("/fake/sessions/{pid}.json")),
            };
            w.add_presence(presence);
            w.blocks.insert(block.clone(), pid);
        }
        w.windows.insert(
            window.clone(),
            Window {
                session: spec.session.clone(),
                label: spec.label.clone(),
                block: block.clone(),
                spec: spec.clone(),
                closed: false,
            },
        );
        Ok(Created {
            window_id: window,
            block_id: block,
        })
    }

    fn block_pid(&self, _session: &str, block: &str) -> Result<Option<u32>, String> {
        let w = self.0.borrow();
        Ok(w.blocks.get(block).copied().filter(|p| w.alive(*p)))
    }

    fn send_text(&self, _session: &str, block: &str, text: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        w.typed.push((block.to_owned(), text.to_owned()));
        if text == "\r" {
            w.press_enter();
        } else {
            w.input = Some(text.to_owned());
        }
        if text == "/exit" {
            w.pending_exit = Some(block.to_owned());
        }
        if text.starts_with("[crew] Stopping") || text.starts_with("[crew] The project is closed") {
            if let Some(dir) = w.writes_handoff.clone() {
                let project = text
                    .rsplit(' ')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(['`', '.']);
                StateDir::new(dir).mark_ready(project, w.clock)?;
            }
        }
        Ok(())
    }

    fn send_key(&self, _session: &str, block: &str, key: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        w.typed.push((block.to_owned(), format!("<{key}>")));
        if key == "enter" {
            w.press_enter();
        }
        if key == "enter" && w.pending_exit.as_deref() == Some(block) && !w.ignores_exit {
            if let Some(pid) = w.blocks.get(block).copied() {
                w.exit(pid);
            }
        }
        Ok(())
    }

    fn wait_exit(&self, _session: &str, block: &str, _timeout: Duration) -> Result<Exit, String> {
        let w = self.0.borrow();
        Ok(match w.blocks.get(block) {
            Some(pid) if w.alive(*pid) => Exit::Running,
            Some(_) if w.rex_loses_exit => Exit::Exited(None),
            Some(pid) => Exit::Exited(w.procs.get(pid).and_then(|p| p.exit_code)),
            None => Exit::Exited(None),
        })
    }

    fn capture(&self, _session: &str, _block: &str) -> Result<String, String> {
        let w = self.0.borrow();
        Ok(if w.trust_dialog || w.untrusted {
            "Do you trust the files in this folder?\n Is this a project you created or one you trust?"
                .to_owned()
        } else {
            format!("❯ {}", w.input.as_deref().unwrap_or_default())
        })
    }

    fn focus_window(&self, _session: &str, window: &str) -> Result<(), String> {
        self.0.borrow_mut().focused.push(window.to_owned());
        Ok(())
    }

    fn rename_window(&self, _session: &str, window: &str, label: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        let win = w.windows.get_mut(window).ok_or("window not found")?;
        label.clone_into(&mut win.label);
        Ok(())
    }

    fn close_window(&self, _session: &str, window: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        let Some(win) = w.windows.get_mut(window) else {
            return Ok(());
        };
        win.closed = true;
        let block = win.block.clone();
        if let Some(pid) = w.blocks.get(&block).copied() {
            if w.alive(pid) {
                w.exit(pid); // SIGHUP: a clean exit
            }
        }
        Ok(())
    }

    fn list_windows(&self, session: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.windows_of(session))
    }

    fn kill_session(&self, session: &str) -> Result<(), String> {
        let open: Vec<String> = self
            .windows_of(session)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        for window in open {
            self.close_window(session, &window)?;
        }
        let mut w = self.0.borrow_mut();
        w.sessions.retain(|(id, _)| id != session);
        w.killed_sessions.push(session.to_owned());
        Ok(())
    }
}

impl FakeRex<'_> {
    fn windows_of(&self, session: &str) -> Vec<(String, String)> {
        let w = self.0.borrow();
        w.windows
            .iter()
            .filter(|(_, win)| !win.closed && win.session == session)
            .map(|(id, win)| (id.clone(), win.label.clone()))
            .collect()
    }
}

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
}

impl Scout for FakeScout<'_> {
    fn project(&self, slug: &str) -> Result<Option<ScoutProject>, String> {
        Ok(self.0.borrow().projects.get(slug).cloned())
    }

    fn list(&self) -> Result<Vec<ScoutRow>, String> {
        Ok(self.0.borrow().rows.clone())
    }

    fn attach(&self, project: &str, task: &str, session_id: &str) -> Result<(), String> {
        self.0.borrow_mut().attached.push((
            project.to_owned(),
            task.to_owned(),
            session_id.to_owned(),
        ));
        Ok(())
    }

    fn block(&self, project: &str, task: &str, question: &str) -> Result<(), String> {
        self.0.borrow_mut().blocked.push((
            project.to_owned(),
            task.to_owned(),
            question.to_owned(),
        ));
        Ok(())
    }
}
