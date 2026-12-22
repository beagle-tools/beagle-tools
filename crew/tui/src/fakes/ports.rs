//! The fake ports over [`World`].

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use super::{flag, Window, World};
use crate::ports::{Created, Exit, Presence, Rex, Scout, ScoutProject, ScoutRow, WindowSpec};
use crate::state::StateDir;

/// What the Rex app answers an action while Remote Control is off.
pub const REMOTE_CONTROL_OFF: &str =
    "Rex.app is not accepting actions. Turn on Remote Control in its Settings under General.";

/// [`Rex`] over the world.
#[derive(Debug)]
pub struct FakeRex<'a>(pub &'a RefCell<World>);
/// [`Host`](crate::ports::Host) over the world.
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
                idle_since: None,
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
        if matches!(key, "enter" | "escape") && !w.screen_sticks {
            w.screens.remove(block);
        }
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

    fn capture(&self, _session: &str, block: &str) -> Result<String, String> {
        let w = self.0.borrow();
        if let Some(screen) = w.screens.get(block) {
            return Ok(screen.clone());
        }
        Ok(if w.trust_dialog || w.untrusted {
            "Do you trust the files in this folder?\n Is this a project you created or one you trust?"
                .to_owned()
        } else {
            format!("❯ {}", w.input.as_deref().unwrap_or_default())
        })
    }

    fn capture_vt(&self, session: &str, block: &str) -> Result<String, String> {
        {
            let w = self.0.borrow();
            if w.vt_fails {
                return Err("rex: unknown flag: --format".to_owned());
            }
            if let Some(vt) = w.vt_screens.get(block) {
                return Ok(vt.clone());
            }
        }
        self.capture(session, block) // plain text is VT without styling
    }

    fn focus_window(&self, _session: &str, window: &str) -> Result<(), String> {
        self.0.borrow_mut().focused.push(window.to_owned());
        Ok(())
    }

    fn show_window(&self, _session: &str, window: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        if w.remote_control_off {
            return Err(REMOTE_CONTROL_OFF.to_owned());
        }
        w.shown.push(window.to_owned());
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
