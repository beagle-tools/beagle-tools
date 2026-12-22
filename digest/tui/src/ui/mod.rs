//! The TUI: three levels in the side list — collections, then a
//! collection's days (newest first), then one day's doc (its overview and
//! sections) — with the highlighted thing rendered on the right.
//!
//! All state lives in [`App`]; key handling ([`App::handle_key`]) is pure
//! state transition plus the occasional opener/clipboard call, so it is
//! unit tested without a terminal. Filesystem changes arrive from a
//! `notify` watcher over a channel and are coalesced into one reload per
//! burst, so a doc fills in live while a job writes it.

mod doc;
mod keys;
mod view;

use std::time::Duration;

use beagle_tui::watch;
use beagle_tui::{DefaultWidth, DocView, SideResize};
use crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::error::{Error, Result};
use crate::model::{Day, Name};
use crate::store::{CollectionSummary, Doc, DocSummary, Section, Store};

/// Which list the side pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Every collection.
    Collections,
    /// One collection's days, newest first.
    Days,
    /// One day's doc: its overview, then its sections.
    Doc,
}

/// Which pane keys act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The side list.
    List,
    /// The content pane.
    Content,
}

/// The whole TUI state.
#[derive(Debug)]
pub struct App {
    store: Store,
    collections: Vec<CollectionSummary>,
    /// Index into `collections`.
    coll: usize,
    /// The open (or highlighted) collection's digests, newest first.
    days: Vec<DocSummary>,
    /// Index into `days`.
    day: usize,
    /// The doc on screen (the highlighted day's).
    doc: Option<Doc>,
    load_error: Option<String>,
    /// In [`Level::Doc`]: 0 = overview, `n` = section `n - 1`.
    item: usize,
    level: Level,
    focus: Focus,
    /// The content pane: its document and the position in it.
    view: DocView,
    status: Option<String>,
    help: bool,
    quit: bool,
    /// The list's width and `w`'s resize mode (not saved across runs).
    side: SideResize,
}

impl App {
    /// Opens the store on the collection list.
    #[must_use]
    pub fn new(store: Store) -> Self {
        let mut app = Self {
            store,
            collections: Vec::new(),
            coll: 0,
            days: Vec::new(),
            day: 0,
            doc: None,
            load_error: None,
            item: 0,
            level: Level::Collections,
            focus: Focus::List,
            view: DocView::new(),
            status: None,
            help: false,
            quit: false,
            side: SideResize::new("list", DefaultWidth::Fixed(view::SIDEBAR_WIDTH)),
        };
        app.collections = app.store.list_collections();
        app.load_days();
        app
    }

    fn collection(&self) -> Option<Name> {
        self.collections
            .get(self.coll)
            .and_then(|c| Name::collection(&c.name).ok())
    }

    fn current_day(&self) -> Option<Day> {
        self.days
            .get(self.day)
            .and_then(|d| Day::parse(&d.date).ok())
    }

    fn selected_section(&self) -> Option<&Section> {
        if self.level != Level::Doc {
            return None;
        }
        let doc = self.doc.as_ref()?;
        self.item.checked_sub(1).and_then(|i| doc.sections.get(i))
    }

    /// Re-reads the highlighted collection's days, then its doc.
    fn load_days(&mut self) {
        self.days = match self.collection() {
            Some(c) => self.store.list_docs(&c).unwrap_or_default(),
            None => Vec::new(),
        };
        self.day = self.day.min(self.days.len().saturating_sub(1));
        self.load_doc();
    }

    /// Re-reads the highlighted day's doc and rebuilds the content pane.
    fn load_doc(&mut self) {
        self.doc = None;
        self.load_error = None;
        if let (Some(c), Some(d)) = (self.collection(), self.current_day()) {
            match self.store.load(&c, d) {
                Ok(doc) => self.doc = Some(doc),
                Err(e) => self.load_error = Some(e.to_string()),
            }
        }
        self.item = self.item.min(self.item_count().saturating_sub(1));
        self.rebuild_doc();
    }

    /// How many rows the side list has at the current level.
    fn item_count(&self) -> usize {
        match self.level {
            Level::Collections => self.collections.len(),
            Level::Days => self.days.len(),
            Level::Doc => self.doc.as_ref().map_or(1, |d| d.sections.len() + 1),
        }
    }

    /// The highlighted row of the side list.
    fn selected(&self) -> usize {
        match self.level {
            Level::Collections => self.coll,
            Level::Days => self.day,
            Level::Doc => self.item,
        }
    }

    fn rebuild_doc(&mut self) {
        let lines = match (&self.doc, self.level) {
            (None, _) => Vec::new(),
            (Some(d), Level::Doc) => match self.item.checked_sub(1) {
                Some(i) => d.sections.get(i).map_or_else(Vec::new, doc::section),
                None => doc::overview(d),
            },
            (Some(d), _) => doc::whole(d),
        };
        self.view.set_doc(lines);
        self.view.reset_position();
    }

    /// Re-reads the store, keeping the same collection, day and section
    /// selected and the reader's place in the content. If the newest day
    /// was on screen and a newer one appeared, follows it.
    pub fn reload(&mut self) {
        let coll = self.collections.get(self.coll).map(|c| c.name.clone());
        let day = self.current_day();
        let was_newest = self.day == 0;
        let section = self.selected_section().map(|s| s.id.clone());
        let keep_view = self.view.position();

        self.collections = self.store.list_collections();
        self.coll = coll
            .and_then(|n| self.collections.iter().position(|c| c.name == n))
            .unwrap_or(0);
        if self.collections.is_empty() {
            self.level = Level::Collections;
        }
        self.days = match self.collection() {
            Some(c) => self.store.list_docs(&c).unwrap_or_default(),
            None => Vec::new(),
        };
        self.day = match day {
            Some(d) if was_newest && self.newest().is_some_and(|n| n > d) => {
                self.status = Some(format!(
                    "new digest: {}",
                    self.newest().map(|n| n.to_string()).unwrap_or_default()
                ));
                0
            }
            Some(d) => self
                .days
                .iter()
                .position(|r| r.date == d.to_string())
                .unwrap_or(0),
            None => 0,
        };
        if self.days.is_empty() && self.level == Level::Doc {
            self.level = Level::Days;
        }
        self.load_doc();
        if let (Some(id), Some(doc)) = (section, &self.doc) {
            if let Some(i) = doc.sections.iter().position(|s| s.id == id) {
                self.item = i + 1;
                self.rebuild_doc();
            }
        }
        // A live reload (a job writing) must not throw the reader back to
        // the top: keep the view and the cursor where they were.
        if self.current_day() == day {
            self.view.set_position(keep_view);
        }
    }

    fn newest(&self) -> Option<Day> {
        self.days.first().and_then(|d| Day::parse(&d.date).ok())
    }

    /// Whether the user asked to quit.
    #[must_use]
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Runs the event loop until the user quits.
    ///
    /// # Errors
    /// [`Error::Terminal`] on draw/poll failures, [`Error::Watch`] if the
    /// watcher can't attach.
    pub fn run(mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        let root = self.store.root().to_path_buf();
        std::fs::create_dir_all(&root).map_err(|e| Error::io(&root, e))?;
        let (_watcher, rx) = watch::watch_dir(&root)?;

        while !self.quit {
            if watch::drain(&rx) {
                self.reload();
            }
            terminal.draw(|frame| view::draw(frame, &mut self))?;
            if event::poll(Duration::from_millis(250))? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Press {
                        self.handle_key(key);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/ui.rs"]
mod tests;
#[cfg(test)]
#[path = "../tests/ui_keymap.rs"]
mod tests_keymap;
