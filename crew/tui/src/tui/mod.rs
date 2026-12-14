//! The crew TUI: `beagle crew` on a terminal (`crew/docs/tui.md`). What it
//! reuses and why: `crew/docs/research/tui.md`.
//!
//! ```text
//! refresh thread: Crew::view() every 2 s, or at once when poked ──▶ CrewView
//!                                                                     │
//! UI thread: keys ▶ keys::map_key ▶ App::apply ▶ Effect   latest() ◀──┘ ▶ App::update ▶ view::draw
//! ```
//!
//! The UI never waits on Rex or scout: building a view shells out per lead
//! (the live checks in [`crate::lead::Crew::status`]), so it runs on its own
//! thread with its own ports.

pub(crate) mod act;
pub(crate) mod app;
pub(crate) mod audit_tab;
pub(crate) mod audit_view;
pub(crate) mod confirm;
pub mod data;
pub(crate) mod detail;
pub(crate) mod host;
pub(crate) mod keys;
pub(crate) mod open;
pub(crate) mod parts;
pub mod refresh;
pub(crate) mod view;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use beagle_tui::chrome::Tone;
use std::sync::mpsc;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::DefaultTerminal;

pub use data::{CrewView, LeadDetail, TaskLine, Watcher, WorkerView};
pub use refresh::Refresher;

use app::{App, Effect};

/// A lead's pane: `(rex session, block)`.
type Pane = (String, String);

/// How long the UI waits for a key before redrawing.
const POLL: Duration = Duration::from_millis(250);

/// Whether stdin and stdout are a terminal (else `beagle crew` prints the
/// status table, as it always has).
pub fn on_terminal() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Opens the TUI on the crew of the default crew.toml. `out` is let go
/// first: the TUI draws on the terminal itself.
pub fn main(out: impl Write, err: &mut dyn Write) -> ExitCode {
    drop(out);
    let path = crate::config::default_path().unwrap_or_default();
    let refresher = refresh::spawn_real(path.clone());
    let jobs = Jobs::new(path);
    let mut terminal = match ratatui::try_init() {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "beagle crew: open the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = run(&mut terminal, &refresher, &jobs);
    ratatui::restore();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(err, "beagle crew: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    terminal: &mut DefaultTerminal,
    refresher: &Refresher<Result<CrewView, String>>,
    jobs: &Jobs,
) -> io::Result<()> {
    let mut app = App::default();
    // The Session tab's capture thread, and the pane it captures.
    let mut capture: Option<(Pane, Refresher<Result<String, String>>)> = None;
    let Some(root) = crate::state::StateDir::default_root() else {
        return Err(io::Error::other("no state folder ($HOME is unset)"));
    };
    let state = crate::state::StateDir::new(root);
    // The Audit tab's loader, and the window it loads.
    let mut audit: Option<(audit_tab::Window, Refresher<AuditLoad>)> = None;
    loop {
        if let Some(built) = refresher.latest() {
            app.update(built);
        }
        let target = app.capture_target();
        if capture.as_ref().map(|(t, _)| t) != target.as_ref() {
            app.session = None;
            capture = target.map(|t| (t.clone(), capture_pane(t)));
        }
        if let Some(text) = capture.as_ref().and_then(|(_, r)| r.latest()) {
            app.session = Some(text);
        }
        if jobs.poll(&mut app) {
            refresher.poke();
        }
        let window = app.on_audit.then_some(app.audit.window);
        if audit.as_ref().map(|(w, _)| *w) != window {
            app.audit.lines = None;
            audit = window.map(|w| (w, load_audit(state.clone(), w, unix_now)));
        }
        if let Some(lines) = audit.as_ref().and_then(|(_, r)| r.latest()) {
            app.audit.lines = Some(lines);
            app.audit.sel = app.audit.sel.min(app.audit_lines().len().saturating_sub(1));
        }
        app.half_page = usize::from(terminal.size()?.height / 2).max(1);
        terminal.draw(|frame| view::draw(frame, &app))?;
        if !event::poll(POLL)? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if app.on_audit && app.audit.typing {
            app.type_query(key);
            continue;
        }
        let effect = if app.show_help {
            app.show_help = false;
            Effect::None
        } else if app.confirm.is_some() {
            app.confirm_key(confirm_answer(key.code))
        } else {
            app.apply(keys::map_key(key))
        };
        match effect {
            Effect::Quit => return Ok(()),
            Effect::Reload => {
                refresher.poke();
                if let Some((_, r)) = &audit {
                    r.poke();
                }
            }
            Effect::Pager(args) => {
                if let Some(problem) = pager(terminal, &args)? {
                    app.status = Some((problem, Tone::Error));
                }
            }
            Effect::Copy(text) => {
                app.status = Some(match beagle_tui::clipboard::copy(&text) {
                    Ok(_) => (format!("copied {}", one_line(&text)), Tone::Ok),
                    Err(e) => (format!("copy: {e}"), Tone::Error),
                });
            }
            Effect::Run(job) => jobs.start(&mut app, job),
            Effect::None => {}
        }
    }
}

/// y / enter → yes, n / esc / q → no, anything else → still asking.
fn confirm_answer(code: KeyCode) -> Option<bool> {
    match code {
        KeyCode::Enter | KeyCode::Char('y') => Some(true),
        KeyCode::Esc | KeyCode::Char('n' | 'q') => Some(false),
        _ => None,
    }
}

/// A job's outcome.
pub(crate) type Done = Result<crate::lead::Report, String>;

/// The job thread's ends: actions go out one at a time, their notices and
/// results come back.
pub(crate) struct Jobs {
    config: std::path::PathBuf,
    /// Who the actions run as: decided once, from the TUI's process.
    actor: crate::lead::Actor,
    pub(crate) notes: (mpsc::Sender<String>, mpsc::Receiver<String>),
    pub(crate) done: (mpsc::Sender<Done>, mpsc::Receiver<Done>),
}

impl Jobs {
    pub(crate) fn new(config: std::path::PathBuf) -> Self {
        Self {
            config,
            actor: crate::authority::caller(),
            notes: mpsc::channel(),
            done: mpsc::channel(),
        }
    }

    /// Runs `job` on its own thread and says so in the footer.
    fn start(&self, app: &mut App, job: act::Job) {
        let label = job.label();
        app.status = Some((format!("{label}…"), Tone::Busy));
        app.busy = Some(label);
        let (path, actor) = (self.config.clone(), self.actor);
        let (notes, done) = (self.notes.0.clone(), self.done.0.clone());
        std::thread::spawn(move || {
            let host = host::TuiHost { notes };
            let result = refresh::on_real_crew(&path, actor, &host, |crew| crew.tui_job(&job))
                .and_then(|(r, _)| r);
            let _ = done.send(result);
        });
    }

    /// Takes the job's notices and result into the footer; `true` when it
    /// ended (the view should refresh now).
    pub(crate) fn poll(&self, app: &mut App) -> bool {
        for note in self.notes.1.try_iter() {
            app.status = Some((one_line(&note), Tone::Info));
        }
        let Ok(result) = self.done.1.try_recv() else {
            return false;
        };
        let label = app.busy.take().unwrap_or_default();
        app.status = Some(match result {
            Ok(report) => {
                let text = if report.is_empty() {
                    format!("{label}: done")
                } else {
                    report.join(" · ")
                };
                (beagle_utils::text::one_line(&text, 300), Tone::Ok)
            }
            Err(e) => (format!("{label}: {}", one_line(&e)), Tone::Error),
        });
        true
    }
}

/// One load of the audit log, newest first.
type AuditLoad = Result<Vec<crate::audit::Line>, String>;

/// The most audit lines the tab keeps (the newest).
const AUDIT_MAX: usize = 5000;

/// A thread reading the audit log in `state` for `window` (the rotated
/// files too) every 5 s while the Audit tab is open; `now` is the clock.
pub(crate) fn load_audit(
    state: crate::state::StateDir,
    window: audit_tab::Window,
    now: fn() -> i64,
) -> Refresher<AuditLoad> {
    Refresher::spawn(Duration::from_secs(5), move || {
        let since = window.secs().map(|s| now() - s);
        let filter = crate::audit::Filter {
            since,
            project: None,
        };
        let mut lines = crate::audit::query(&state, &filter);
        lines.reverse();
        lines.truncate(AUDIT_MAX);
        Ok(lines)
    })
}

/// Now, in Unix seconds.
fn unix_now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// A thread capturing the lead's pane (`rex capture`) every 2 s.
fn capture_pane((session, block): Pane) -> Refresher<Result<String, String>> {
    let rex = crate::system::RexCli::default();
    Refresher::spawn(refresh::EVERY, move || {
        crate::ports::Rex::capture(&rex, &session, &block)
    })
}

/// Runs `beagle <args>` (this binary) into a pager with the TUI
/// suspended; `Some(problem)` when it fails.
fn pager(terminal: &mut DefaultTerminal, args: &[String]) -> io::Result<Option<String>> {
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
    use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen};
    let exe = std::env::current_exe()?;
    disable_raw_mode()?;
    crossterm::execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show)?;
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg("\"$0\" \"$@\" 2>&1 | ${PAGER:-less -R}")
        .arg(exe)
        .args(args)
        .status();
    enable_raw_mode()?;
    crossterm::execute!(io::stdout(), EnterAlternateScreen)?;
    terminal.clear()?;
    let what = format!("beagle {}", args.join(" "));
    Ok(match status {
        Ok(s) if s.success() => None,
        Ok(s) => Some(format!("{what}: {s}")),
        Err(e) => Some(format!("{what}: {e}")),
    })
}

/// `text` on one line, cut to fit a footer.
fn one_line(text: &str) -> String {
    beagle_utils::text::one_line(text, 160)
}
