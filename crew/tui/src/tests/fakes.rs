//! Fake Rex, host and scout over one shared [`World`]: windows run a fake
//! `claude` that writes a presence file, obeys `/exit` and SIGTERM unless
//! told not to, and can be `kill -9`ed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ports::{Created, Exit, Host, Presence, Rex, Scout, ScoutProject, ScoutRow, WindowSpec};
use crate::state::StateDir;

/// A fake process.
#[derive(Debug, Clone)]
pub struct Proc {
    pub alive: bool,
    pub argv: String,
    /// How it ended: 0 for a clean exit, 137 for `kill -9`.
    pub exit_code: Option<i32>,
}

/// A fake window.
#[derive(Debug, Clone)]
pub struct Window {
    pub session: String,
    pub label: String,
    pub block: String,
    pub spec: WindowSpec,
    pub closed: bool,
}

/// Everything the fakes share, plus knobs.
#[allow(clippy::struct_excessive_bools)] // knobs, one per failure a test switches on
#[derive(Debug, Default)]
pub struct World {
    pub sessions: Vec<(String, String)>,
    pub windows: BTreeMap<String, Window>,
    pub blocks: BTreeMap<String, u32>,
    pub procs: BTreeMap<u32, Proc>,
    pub presences: Vec<Presence>,
    pub typed: Vec<(String, String)>,
    pub focused: Vec<String>,
    pub attached: Vec<(String, String, String)>,
    pub projects: BTreeMap<String, ScoutProject>,
    /// What `Scout::list` answers.
    pub rows: Vec<ScoutRow>,
    pub clock: i64,
    next: u32,
    pending_exit: Option<String>,
    input: Option<String>,
    // Knobs.
    pub claude_fails: bool,
    pub trust_dialog: bool,
    pub untrusted: bool,
    pub ignores_exit: bool,
    pub ignores_term: bool,
    /// Enters lost before Claude's input box takes them (after a resume).
    pub swallow_enters: u32,
    /// When set, a lead asked to stop runs `beagle crew ready` here.
    pub writes_handoff: Option<PathBuf>,
    /// `beagle sandbox stop` calls.
    pub sandboxes_stopped: Vec<String>,
}

impl World {
    pub fn new() -> RefCell<Self> {
        RefCell::new(Self {
            clock: 1_797_000_000,
            next: 100,
            ..Self::default()
        })
    }

    fn id(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}:{}", self.next)
    }

    /// A process outside crew (another session, a stray `--resume`).
    pub fn spawn(&mut self, argv: &str) -> u32 {
        self.next += 1;
        let pid = self.next;
        self.procs.insert(
            pid,
            Proc {
                alive: true,
                argv: argv.to_owned(),
                exit_code: None,
            },
        );
        pid
    }

    /// `kill -9`: the process dies (exit 137), its presence file stays.
    pub fn kill9(&mut self, pid: u32) {
        self.end(pid, 137);
    }

    fn end(&mut self, pid: u32, code: i32) {
        if let Some(p) = self.procs.get_mut(&pid) {
            if p.alive {
                p.exit_code = Some(code);
            }
            p.alive = false;
        }
    }

    /// A clean exit (0): the presence file goes too.
    pub fn exit(&mut self, pid: u32) {
        self.end(pid, 0);
        self.presences.retain(|p| p.pid != pid);
    }

    fn press_enter(&mut self) {
        if self.swallow_enters > 0 {
            self.swallow_enters -= 1;
        } else {
            self.input = None;
        }
    }

    pub fn open_windows(&self) -> Vec<&Window> {
        self.windows.values().filter(|w| !w.closed).collect()
    }

    pub fn alive(&self, pid: u32) -> bool {
        self.procs.get(&pid).is_some_and(|p| p.alive)
    }
}

/// The value after `flag` in `argv`.
pub fn flag<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let i = argv.iter().position(|a| a == flag)?;
    argv.get(i + 1).map(String::as_str)
}

pub struct FakeRex<'a>(pub &'a RefCell<World>);
pub struct FakeHost<'a>(pub &'a RefCell<World>);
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
            w.presences.push(Presence {
                pid,
                session_id,
                name: flag(&spec.argv, "--name").map(str::to_owned),
                cwd: Some(spec.cwd.display().to_string()),
                file: PathBuf::from(format!("/fake/sessions/{pid}.json")),
            });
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
                    .unwrap()
                    .trim_end_matches(['`', '.']);
                StateDir::new(dir).mark_ready(project, w.clock).unwrap();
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
            Some(pid) => Exit::Exited(w.procs.get(pid).and_then(|p| p.exit_code)),
            None => Exit::Exited(None),
        })
    }

    fn capture(&self, _session: &str, _block: &str) -> Result<String, String> {
        let w = self.0.borrow();
        Ok(if w.trust_dialog {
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
        win.label = label.to_owned();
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

    fn terminate(&self, pid: u32) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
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
        self.0.borrow_mut().clock += secs;
    }

    fn stop_sandbox(&self, id: &str) -> Result<(), String> {
        self.0.borrow_mut().sandboxes_stopped.push(id.to_owned());
        Ok(())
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
}
