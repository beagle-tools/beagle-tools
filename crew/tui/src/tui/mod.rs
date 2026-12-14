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
pub(crate) mod keys;
pub mod refresh;
pub(crate) mod view;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;

pub use data::{CrewView, LeadDetail, TaskLine, Watcher, WorkerView};
pub use refresh::Refresher;

use app::{App, Effect};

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
    loop {
        if let Some(built) = refresher.latest() {
            app.update(built);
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
            Effect::None => {}
        }
    }
}
