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

pub(crate) mod app;
pub mod data;
pub(crate) mod detail;
pub(crate) mod keys;
pub(crate) mod open;
pub(crate) mod parts;
pub mod refresh;
pub(crate) mod view;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use beagle_tui::chrome::Tone;
use crossterm::event::{self, Event, KeyEventKind};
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
    let refresher = refresh::spawn_real(path);
    let mut terminal = match ratatui::try_init() {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "beagle crew: open the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = run(&mut terminal, &refresher);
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
) -> io::Result<()> {
    let mut app = App::default();
    // The Session tab's capture thread, and the pane it captures.
    let mut capture: Option<(Pane, Refresher<Result<String, String>>)> = None;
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
        let effect = if app.show_help {
            app.show_help = false;
            Effect::None
        } else {
            app.apply(keys::map_key(key))
        };
        match effect {
            Effect::Quit => return Ok(()),
            Effect::Reload => refresher.poke(),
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
            Effect::None => {}
        }
    }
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

/// The first line of `text`, cut to fit a footer.
fn one_line(text: &str) -> String {
    beagle_utils::text::one_line(text, 60)
}
