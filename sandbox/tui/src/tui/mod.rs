//! `beagle sandbox` with no arguments: a live TUI over the run folders.
//! A list of runs (status, plan, attempt, round, spend, runtime, last
//! event); `enter` opens one (status, checkpoint, PR stack, `runner.log`,
//! and a traffic tab fed by `net`'s parser); `s` stops, `R` resumes, `d` /
//! `a` block or allow a host, `o` shows its scout project.
//!
//! ```text
//! run folders ──every 2 s──▶ data::rows / data::detail ─┐
//! logs/proxy-access.log ──every 250 ms──▶ traffic::Feed ─┼─▶ App ──▶ view / detail
//! keys ──▶ keys::map_key ──▶ App::apply ──▶ Effect ─────┘
//!                                            └─▶ spawn `beagle sandbox stop|resume|net …`
//! ```
//!
//! Actions run as the same CLI commands in the background (their output
//! goes to `<run>/logs/tui-<verb>.log`), so the TUI never blocks on a
//! six-minute stop and does exactly what the command line does.

mod app;
mod confirm;
pub(crate) mod data;
mod detail;
mod keys;
mod traffic;
mod view;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod actions_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod keymap_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use beagle_tui::chrome::Tone;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::net::podman::run_dir;
use crate::PROGRAM;
use app::{App, Effect, Job};

const POLL: Duration = Duration::from_millis(250);
const REFRESH_EVERY: Duration = Duration::from_secs(2);

/// A background command and where its output went.
struct Running {
    job: Job,
    child: Child,
    log: PathBuf,
}

/// Opens the TUI over `$HOME`'s run folders.
pub(crate) fn main(err: &mut dyn Write) -> ExitCode {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        let _ = writeln!(err, "{PROGRAM}: HOME is not set");
        return ExitCode::FAILURE;
    };
    let mut terminal = match ratatui::try_init() {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: open the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = run(&mut terminal, home);
    ratatui::restore();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(terminal: &mut DefaultTerminal, home: PathBuf) -> io::Result<()> {
    let mut app = App::new(
        home,
        time::OffsetDateTime::now_utc,
        crate::run::control::alive,
    );
    let mut jobs: Vec<Running> = Vec::new();
    let mut last_refresh = Instant::now();
    loop {
        app.half_page = usize::from(terminal.size()?.height / 2).max(1);
        terminal.draw(|frame| view::draw(frame, &mut app))?;
        if event::poll(POLL)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    let effect = if app.show_help {
                        app.show_help = false;
                        Effect::None
                    } else if app.confirm.is_some() {
                        app.confirm_key(confirm_answer(key.code))
                    } else {
                        app.apply(keys::map_key(key))
                    };
                    if execute(terminal, &mut app, &mut jobs, effect)? {
                        return Ok(());
                    }
                }
            }
        }
        app.poll_traffic();
        if reap(&mut app, &mut jobs) || last_refresh.elapsed() >= REFRESH_EVERY {
            app.refresh();
            last_refresh = Instant::now();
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

/// Carries out `effect`; `true` to quit.
fn execute(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    jobs: &mut Vec<Running>,
    effect: Effect,
) -> io::Result<bool> {
    match effect {
        Effect::None => {}
        Effect::Quit => return Ok(true),
        Effect::Reload => {
            app.refresh();
            app.set_status("reloaded", Tone::Ok);
        }
        Effect::Copy { text, what } => match beagle_tui::clipboard::copy(&text) {
            Ok(_) => app.set_status(format!("copied {what}"), Tone::Ok),
            Err(e) => app.set_status(format!("copy failed: {e}"), Tone::Error),
        },
        Effect::Scout(project, task) => {
            let message = scout_show(terminal, &project, task.as_deref())?;
            if let Some(m) = message {
                app.set_status(m, Tone::Error);
            }
        }
        Effect::Spawn(job) => match spawn(&app.home, &job) {
            Ok(running) => {
                app.set_status(format!("{}: {}…", job.id, job.what), Tone::Busy);
                jobs.push(running);
            }
            Err(e) => app.set_status(format!("{}: {e}", job.what), Tone::Error),
        },
    }
    Ok(false)
}

/// Starts `beagle <job.args>` with its output in `<run>/logs/tui-<verb>.log`.
fn spawn(home: &Path, job: &Job) -> Result<Running, String> {
    let exe = std::env::current_exe().map_err(|e| format!("find the beagle binary: {e}"))?;
    let verb = job.what.split(' ').next().unwrap_or("job");
    let log = run_dir(home, &job.id).join(format!("logs/tui-{verb}.log"));
    let file = fs::File::create(&log).map_err(|e| format!("open {}: {e}", log.display()))?;
    let err = file.try_clone().map_err(|e| e.to_string())?;
    let child = Command::new(exe)
        .args(&job.args)
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("start it: {e}"))?;
    Ok(Running {
        job: job.clone(),
        child,
        log,
    })
}

/// Says how finished background commands ended; `true` when one did.
fn reap(app: &mut App, jobs: &mut Vec<Running>) -> bool {
    let mut any = false;
    jobs.retain_mut(|r| match r.child.try_wait() {
        Ok(None) => true,
        Ok(Some(status)) => {
            any = true;
            let last = data::tail_lines(&r.log, 1).pop().unwrap_or_default();
            let (what, id) = (&r.job.what, &r.job.id);
            if status.success() {
                app.set_status(format!("{id}: {what} done. {last}"), Tone::Ok);
            } else {
                app.set_status(format!("{id}: {what} failed: {last}"), Tone::Error);
            }
            false
        }
        Err(_) => false,
    });
    any
}

/// `o`: leaves the TUI for `beagle scout show <project>` in a pager,
/// followed by the task's file when the run reports into a lead's task.
fn scout_show(
    terminal: &mut DefaultTerminal,
    project: &str,
    task: Option<&str>,
) -> io::Result<Option<String>> {
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
    use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen};
    let exe = std::env::current_exe()?;
    disable_raw_mode()?;
    crossterm::execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show)?;
    let status = Command::new("sh")
        .arg("-c")
        .arg(
            "{ \"$0\" scout show \"$1\"; [ -z \"$2\" ] || { echo; cat \"$(\"$0\" scout path \"$1\" \"$2\")\"; }; } \
             2>&1 | ${PAGER:-less -R}",
        )
        .arg(exe)
        .arg(project)
        .arg(task.unwrap_or_default())
        .status();
    enable_raw_mode()?;
    crossterm::execute!(io::stdout(), EnterAlternateScreen)?;
    terminal.clear()?;
    Ok(match status {
        Ok(s) if s.success() => None,
        Ok(s) => Some(format!("scout show {project}: {s}")),
        Err(e) => Some(format!("scout show {project}: {e}")),
    })
}
