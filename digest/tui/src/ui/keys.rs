//! Key handling: one state transition per key press.

use beagle_tui::{clipboard, links, pane_resize};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Focus, Level};

/// The help sheet: `(keys, what they do)`.
pub(super) const HELP: &[(&str, &str)] = &[
    (
        "j / k  ↓ / ↑",
        "list: pick a row · content: move the line cursor",
    ),
    (
        "enter",
        "open: collection → its days → the digest → the content pane",
    ),
    (
        "esc  b",
        "back: end a selection, leave the content, go up a level",
    ),
    ("J / K  space", "move through the content (from anywhere)"),
    ("ctrl-d / ctrl-u", "half page down / up"),
    ("g / G", "top / bottom"),
    ("[ / ]", "older / newer day"),
    ("v", "content: start / end a line selection"),
    (
        "y",
        "content: copy the line (or selection) · list: copy the section's link",
    ),
    ("Y", "copy the section's link"),
    ("i", "copy the id (collection, date, section)"),
    ("o", "open the section's link"),
    ("h / l  ← / →", "pan wide lines sideways"),
    ("r", "reload from disk (it also reloads by itself)"),
    pane_resize::HELP,
    ("?", "toggle this help"),
    ("q  Q  ctrl-c", "quit"),
];

impl App {
    /// Applies one key press.
    pub fn handle_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.side.is_active() {
            let total = self.side.last_total();
            self.status = self.side.handle_key(key, total).status;
            return;
        }
        if self.help {
            // Any key closes help; q and Q still quit.
            self.help = false;
            if matches!(key.code, KeyCode::Char('q' | 'Q')) {
                self.quit = true;
            }
            return;
        }
        self.status = None;
        if self.view.nav_key(key.code, ctrl) {
            return;
        }
        match key.code {
            KeyCode::Char('q' | 'Q') => self.quit = true,
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('w') => self.side.start(),
            KeyCode::Enter => self.open(),
            // Tab cycles tabs in every beagle TUI; digest has none.
            KeyCode::Tab | KeyCode::BackTab => {
                self.status = Some("no tabs here — enter opens, esc goes back".to_owned());
            }
            KeyCode::Esc | KeyCode::Char('b') if self.view.anchor.is_some() => {
                self.view.anchor = None;
            }
            KeyCode::Esc | KeyCode::Char('b') => self.back(),
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::Char('v') if self.focus == Focus::Content => {
                self.status = self.view.toggle_visual().map(str::to_owned);
            }
            KeyCode::Char('y') if self.focus == Focus::Content => {
                self.status = Some(self.view.yank());
            }
            KeyCode::Char('[') => self.switch_day(1),
            KeyCode::Char(']') => self.switch_day(-1),
            KeyCode::Char('o') => self.open_link(),
            KeyCode::Char('i') => self.copy_id(),
            KeyCode::Char('y' | 'Y') => self.copy_link(),
            KeyCode::Char('r') => {
                self.reload();
                self.status = Some("reloaded".to_owned());
            }
            _ => {}
        }
    }

    /// `Enter`: one level in, and from the doc into the content pane.
    fn open(&mut self) {
        match self.level {
            Level::Collections if self.collections.is_empty() => {
                self.status = Some("no collections yet".to_owned());
            }
            Level::Collections => {
                self.level = Level::Days;
                self.rebuild_doc();
            }
            Level::Days if self.days.is_empty() => {
                self.status = Some("no digests in this collection yet".to_owned());
            }
            Level::Days => {
                self.level = Level::Doc;
                self.item = 0;
                self.rebuild_doc();
            }
            Level::Doc if self.focus == Focus::List => {
                // Entering the content puts the cursor on the first visible line.
                self.focus = Focus::Content;
                self.view.enter();
            }
            Level::Doc => {}
        }
    }

    /// `Esc`/`b`: out of the content pane, else one level up.
    fn back(&mut self) {
        if self.focus == Focus::Content {
            self.focus = Focus::List;
            return;
        }
        match self.level {
            Level::Doc => self.level = Level::Days,
            Level::Days => self.level = Level::Collections,
            Level::Collections => return,
        }
        self.rebuild_doc();
    }

    fn step(&mut self, delta: isize) {
        if self.focus == Focus::Content {
            self.view.move_cursor(delta);
            return;
        }
        let last = self.item_count().saturating_sub(1);
        let next = self.selected().saturating_add_signed(delta).min(last);
        if next == self.selected() {
            return;
        }
        match self.level {
            Level::Collections => {
                self.coll = next;
                self.day = 0;
                self.load_days();
            }
            Level::Days => {
                self.day = next;
                self.load_doc();
            }
            Level::Doc => {
                self.item = next;
                self.rebuild_doc();
            }
        }
    }

    /// `delta` > 0 moves to an older day (days are newest first). Keeps the
    /// level, and the section when the other day has one with the same id.
    fn switch_day(&mut self, delta: isize) {
        if self.level == Level::Collections {
            self.status = Some("open a collection (enter) to move between days".to_owned());
            return;
        }
        let Some(next) = self
            .day
            .checked_add_signed(delta)
            .filter(|i| *i < self.days.len())
        else {
            self.status = Some(
                if delta > 0 {
                    "no older digest"
                } else {
                    "already on the newest digest"
                }
                .to_owned(),
            );
            return;
        };
        let section = self.selected_section().map(|s| s.id.clone());
        self.day = next;
        self.item = 0;
        self.load_doc();
        if let (Some(id), Some(doc)) = (section, &self.doc) {
            if let Some(i) = doc.sections.iter().position(|s| s.id == id) {
                self.item = i + 1;
                self.rebuild_doc();
            }
        }
    }

    fn open_link(&mut self) {
        let Some(s) = self.selected_section() else {
            self.status = Some("pick a section to open its link".to_owned());
            return;
        };
        let (title, link) = (s.title().to_owned(), s.header.link.clone());
        self.status = Some(match link {
            Some(url) => match links::open_url(&url) {
                Ok(()) => format!("opened {url}"),
                Err(e) => e.to_string(),
            },
            None => format!("{title} has no link"),
        });
    }

    fn copy_link(&mut self) {
        let Some(s) = self.selected_section() else {
            self.status = Some("pick a section to copy its link".to_owned());
            return;
        };
        let Some(link) = s.header.link.clone() else {
            self.status = Some(format!("{} has no link", s.title()));
            return;
        };
        self.copy(&link);
    }

    /// `i`: copy what is on screen as an id — `acme`, `acme 2026-12-22`, or
    /// `acme 2026-12-22 globex` — handy for pointing an agent at it.
    fn copy_id(&mut self) {
        let Some(coll) = self.collection() else {
            self.status = Some("no collection on screen".to_owned());
            return;
        };
        let mut text = coll.to_string();
        if self.level != Level::Collections {
            if let Some(day) = self.current_day() {
                text = format!("{text} {day}");
            }
        }
        if let Some(s) = self.selected_section() {
            text = format!("{text} {}", s.id);
        }
        self.copy(&text);
    }

    fn copy(&mut self, text: &str) {
        self.status = Some(match clipboard::copy(text) {
            Ok(_) => format!("copied {text}"),
            Err(e) => e.to_string(),
        });
    }
}
