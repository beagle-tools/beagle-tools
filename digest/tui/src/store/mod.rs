//! The docs store: the directory tree under the store root.
//!
//! ```text
//! <root>/
//!   acme/                    a collection (one per job)
//!     2026-12-22/            one doc per day
//!       overview.md          +++ title, created +++ then the overview
//!       sections/
//!         globex.md          +++ title, tag, link +++ then the body
//!         initech.md
//! ```
//!
//! Sections show in file-name order, so a job that wants a fixed order
//! names them `01-globex`, `02-initech`. Every file read is size-capped,
//! and anything malformed degrades to a warning rather than an error —
//! docs are written by agents and must never take the TUI down.

mod export;
mod files;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{Error, Result};
use crate::front;
use crate::model::{Day, Name, OverviewHeader, SectionHeader};
pub use export::export_markdown;
use files::{create_dir, entries, name_of, read_capped, read_text, write_atomic};

/// Largest file the store will load (2 MiB).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// A doc's overview file.
pub const OVERVIEW_MD: &str = "overview.md";
/// The folder holding a doc's section files.
pub const SECTIONS: &str = "sections";

const OVERVIEW_TEMPLATE: &str = "> Waiting for the overview…\n";
const SECTION_TEMPLATE: &str = "> Waiting for the write-up…\n";

/// One row of `beagle digest list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CollectionSummary {
    /// The collection's name.
    pub name: String,
    /// How many digests (days) it has.
    pub digests: usize,
    /// Its newest day (`YYYY-MM-DD`).
    pub latest: Option<String>,
}

/// One row of `beagle digest list <collection>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocSummary {
    /// The collection.
    pub collection: String,
    /// The day (`YYYY-MM-DD`).
    pub date: String,
    /// The day's headline.
    pub title: Option<String>,
    /// How many sections it has.
    pub sections: usize,
}

/// One section of a doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Its id (the file name without `.md`).
    pub id: String,
    /// Its header.
    pub header: SectionHeader,
    /// Its markdown body.
    pub body: String,
}

impl Section {
    /// The title, or the id when the header has none.
    #[must_use]
    pub fn title(&self) -> &str {
        if self.header.title.trim().is_empty() {
            &self.id
        } else {
            &self.header.title
        }
    }
}

/// A fully loaded doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    /// The collection it belongs to.
    pub collection: Name,
    /// Its day.
    pub date: Day,
    /// The overview's header.
    pub header: OverviewHeader,
    /// The overview's markdown body.
    pub overview: String,
    /// Sections in file-name order.
    pub sections: Vec<Section>,
    /// Problems that were skipped over while loading.
    pub warnings: Vec<String>,
}

/// Handle on a store root.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// A store rooted at `root` (which need not exist yet).
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The store root (the directory holding the collections).
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/<collection>/`.
    #[must_use]
    pub fn collection_dir(&self, collection: &Name) -> PathBuf {
        self.root.join(collection.as_str())
    }

    /// `<root>/<collection>/<date>/`.
    #[must_use]
    pub fn doc_dir(&self, collection: &Name, date: Day) -> PathBuf {
        self.collection_dir(collection).join(date.to_string())
    }

    /// Every collection on disk, by name. Directories whose names aren't
    /// valid collection names (`.git`, …) are ignored.
    #[must_use]
    pub fn collections(&self) -> Vec<Name> {
        entries(&self.root, Path::is_dir)
            .iter()
            .filter_map(|p| Name::collection(&name_of(p)).ok())
            .collect()
    }

    /// Every day of `collection` on disk, newest first; directories that
    /// aren't dates are ignored.
    #[must_use]
    pub fn days(&self, collection: &Name) -> Vec<Day> {
        let mut days: Vec<Day> = entries(&self.collection_dir(collection), Path::is_dir)
            .iter()
            .filter_map(|p| Day::parse(&name_of(p)).ok())
            .collect();
        days.sort_unstable_by(|a, b| b.cmp(a));
        days
    }

    /// The newest day of `collection`.
    ///
    /// # Errors
    /// [`Error::NoSuchCollection`] or [`Error::NoDocs`].
    pub fn latest(&self, collection: &Name) -> Result<Day> {
        if !self.collection_dir(collection).is_dir() {
            return Err(Error::NoSuchCollection(collection.to_string()));
        }
        self.days(collection)
            .into_iter()
            .next()
            .ok_or_else(|| Error::NoDocs(collection.to_string()))
    }

    /// One row per collection.
    #[must_use]
    pub fn list_collections(&self) -> Vec<CollectionSummary> {
        self.collections()
            .into_iter()
            .map(|name| {
                let days = self.days(&name);
                CollectionSummary {
                    digests: days.len(),
                    latest: days.first().map(ToString::to_string),
                    name: name.to_string(),
                }
            })
            .collect()
    }

    /// One row per doc of `collection`, newest first.
    ///
    /// # Errors
    /// [`Error::NoSuchCollection`].
    pub fn list_docs(&self, collection: &Name) -> Result<Vec<DocSummary>> {
        if !self.collection_dir(collection).is_dir() {
            return Err(Error::NoSuchCollection(collection.to_string()));
        }
        Ok(self
            .days(collection)
            .into_iter()
            .map(|date| {
                let dir = self.doc_dir(collection, date);
                let title = read_capped(&dir.join(OVERVIEW_MD))
                    .ok()
                    .flatten()
                    .and_then(|t| front::parse::<OverviewHeader>(&t).ok().map(|(h, _)| h))
                    .and_then(|h| h.title);
                DocSummary {
                    collection: collection.to_string(),
                    date: date.to_string(),
                    title,
                    sections: section_files(&dir).len(),
                }
            })
            .collect())
    }

    /// Loads the doc of `collection` for `date`.
    ///
    /// # Errors
    /// [`Error::NoSuchDoc`] when its directory is missing. Everything
    /// inside it degrades to warnings instead.
    pub fn load(&self, collection: &Name, date: Day) -> Result<Doc> {
        let dir = self.doc_dir(collection, date);
        if !dir.is_dir() {
            return Err(Error::NoSuchDoc(collection.to_string(), date.to_string()));
        }
        let mut warnings = Vec::new();
        let overview_path = dir.join(OVERVIEW_MD);
        let text = read_text(&overview_path, &mut warnings);
        let (header, overview) = parse_or_warn(&text, &overview_path, &mut warnings);
        let sections = section_files(&dir)
            .into_iter()
            .map(|path| {
                let text = read_text(&path, &mut warnings);
                let (header, body) = parse_or_warn(&text, &path, &mut warnings);
                Section {
                    id: path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    header,
                    body,
                }
            })
            .collect();
        Ok(Doc {
            collection: collection.clone(),
            date,
            header,
            overview,
            sections,
            warnings,
        })
    }

    /// Creates the doc of `collection` for `date` when it is missing, then
    /// sets its title (when given) and overview body (when given), keeping
    /// whatever is not given. Returns the doc's directory.
    ///
    /// # Errors
    /// [`Error::Io`] on write failures.
    pub fn upsert_doc(
        &self,
        collection: &Name,
        date: Day,
        title: Option<&str>,
        body: Option<&str>,
        created: &str,
    ) -> Result<PathBuf> {
        let dir = self.doc_dir(collection, date);
        create_dir(&dir.join(SECTIONS))?;
        let path = dir.join(OVERVIEW_MD);
        let existing = read_capped(&path)?;
        let (mut header, old_body) = match &existing {
            Some(text) => front::parse::<OverviewHeader>(text).map_err(|e| toml_error(&path, e))?,
            None => (
                OverviewHeader {
                    created: Some(created.to_owned()),
                    ..OverviewHeader::default()
                },
                OVERVIEW_TEMPLATE,
            ),
        };
        if let Some(title) = title {
            header.title = Some(title.to_owned());
        }
        let body = body.unwrap_or(old_body);
        if existing.is_none() || title.is_some() || body != old_body {
            write_atomic(&path, &front::render(&header, body)?)?;
        }
        Ok(dir)
    }

    /// Writes section `id` of the doc of `collection` for `date` (creating
    /// the doc when it is missing): the header always, the body when given
    /// (else the existing body, or a placeholder). Returns the section file.
    ///
    /// # Errors
    /// [`Error::Io`] on write failures, [`Error::ParseToml`] when the
    /// existing file's header is broken and no body is given.
    pub fn upsert_section(
        &self,
        collection: &Name,
        date: Day,
        id: &Name,
        header: &SectionHeader,
        body: Option<&str>,
        created: &str,
    ) -> Result<PathBuf> {
        let dir = self.upsert_doc(collection, date, None, None, created)?;
        let path = dir.join(SECTIONS).join(format!("{id}.md"));
        let body = match body {
            Some(body) => body.to_owned(),
            None => match read_capped(&path)? {
                Some(text) => front::parse::<SectionHeader>(&text)
                    .map_err(|e| toml_error(&path, e))?
                    .1
                    .to_owned(),
                None => SECTION_TEMPLATE.to_owned(),
            },
        };
        write_atomic(&path, &front::render(header, &body)?)?;
        Ok(path)
    }
}

/// A doc's section files (`sections/*.md` with a valid id), by name.
fn section_files(doc_dir: &Path) -> Vec<PathBuf> {
    entries(&doc_dir.join(SECTIONS), |p| {
        p.is_file()
            && p.extension().is_some_and(|e| e == "md")
            && p.file_stem()
                .is_some_and(|s| Name::section(&s.to_string_lossy()).is_ok())
    })
}

fn toml_error(path: &Path, e: toml::de::Error) -> Error {
    Error::ParseToml {
        path: path.to_owned(),
        source: Box::new(e),
    }
}

/// A file's header and body; a broken header warns and the whole text is
/// shown as the body, so nothing a job wrote is hidden.
fn parse_or_warn<T: serde::de::DeserializeOwned + Default>(
    text: &str,
    path: &Path,
    warnings: &mut Vec<String>,
) -> (T, String) {
    match front::parse::<T>(text) {
        Ok((header, body)) => (header, body.to_owned()),
        Err(e) => {
            warnings.push(toml_error(path, e).to_string());
            (T::default(), text.to_owned())
        }
    }
}

#[cfg(test)]
#[path = "../tests/store.rs"]
mod tests;
