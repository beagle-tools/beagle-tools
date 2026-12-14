//! `features.toml`: reading it forgivingly, writing it back.

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::{find, Feature, FEATURES};

/// The most of `features.toml` that is read; a bigger file is "broken".
const MAX_BYTES: u64 = 64 * 1024;

/// The comment every write puts at the top of the file.
const HEADER: &str = "\
# Which beagle tools are on. A tool not listed is on.
# Change it with `beagle features on|off <tool>` so background parts follow.
";

/// The switches as read from `features.toml`.
///
/// Reading never fails: a missing file means every tool is on, and a file
/// that can't be read or parsed means every tool is on *and* the file is
/// [`broken`](Self::is_broken), so it is never overwritten. Unknown names
/// (a newer beagle's tools, typos), core tools and non-boolean values are
/// ignored, each with a [problem](Self::problems), and kept on write.
#[derive(Debug, Clone, Default)]
pub struct Switches {
    /// Known, non-core tools set to `false`.
    off: BTreeSet<&'static str>,
    /// The whole file as parsed, so a write keeps what it doesn't own.
    table: toml::Table,
    problems: Vec<String>,
    broken: bool,
}

impl Switches {
    /// Reads `path`; see the type's docs for how problems degrade.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        match read_capped(path) {
            Ok(None) => Self::default(),
            Ok(Some(text)) => Self::parse(&text),
            Err(e) => Self::broken(format!(
                "{} can't be read ({e}); every tool is on until it is fixed",
                path.display()
            )),
        }
    }

    /// Reads the file at [`super::path`]; with no home directory, every
    /// tool is on.
    #[must_use]
    pub fn load_default() -> Self {
        super::path().map_or_else(Self::default, |p| Self::load(&p))
    }

    /// Parses the file's text; see the type's docs.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let table: toml::Table = match text.parse() {
            Ok(t) => t,
            Err(e) => {
                let why = e.message().trim().to_owned();
                return Self::broken(format!(
                    "features.toml is not valid TOML ({why}); every tool is on until it is fixed"
                ));
            }
        };
        let mut s = Self {
            table,
            ..Self::default()
        };
        for key in s.table.keys().filter(|k| *k != "features") {
            s.problems
                .push(format!("features.toml: `{key}` is not a setting; ignored"));
        }
        match s.table.get("features") {
            None => {}
            Some(toml::Value::Table(entries)) => {
                let (off, problems) = read_entries(entries);
                s.off = off;
                s.problems.extend(problems);
            }
            Some(_) => {
                s.problems.push(
                    "features.toml: `features` must be a table ([features]); \
                     every tool is on until it is fixed"
                        .to_owned(),
                );
                s.broken = true;
            }
        }
        s
    }

    fn broken(problem: String) -> Self {
        Self {
            problems: vec![problem],
            broken: true,
            ..Self::default()
        }
    }

    /// Whether `id` is on. Core tools, the binary's own commands and names
    /// the registry doesn't know are always on.
    #[must_use]
    pub fn is_on(&self, id: &str) -> bool {
        !self.off.contains(id)
    }

    /// The tools that are off, in registry order.
    pub fn off(&self) -> impl Iterator<Item = &'static Feature> + '_ {
        FEATURES.iter().filter(|f| self.off.contains(f.id))
    }

    /// What was wrong with the file, as sentences to show the user.
    #[must_use]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The file couldn't be read, so every tool is on and
    /// [`save`](Self::save) refuses to overwrite it.
    #[must_use]
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Turns `feature` on (its line is removed) or off (`<id> = false`).
    /// Core tools are left alone.
    pub fn set(&mut self, feature: &'static Feature, on: bool) {
        if feature.core {
            return;
        }
        let entries = self
            .table
            .entry("features")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let toml::Value::Table(entries) = entries else {
            return;
        };
        if on {
            entries.remove(feature.id);
            self.off.remove(feature.id);
        } else {
            entries.insert(feature.id.to_owned(), toml::Value::Boolean(false));
            self.off.insert(feature.id);
        }
    }

    /// The file's new text: the header comment, then the table.
    ///
    /// # Errors
    /// When the table can't be written as TOML, which only a value TOML
    /// can't hold would cause.
    pub fn render(&self) -> Result<String, toml::ser::Error> {
        let mut table = self.table.clone();
        // An empty `[features]` still tells a reader where lines go.
        table
            .entry("features")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        Ok(format!("{HEADER}\n{}", toml::to_string(&table)?))
    }

    /// Writes [`render`](Self::render) to `path` atomically, creating its
    /// directory.
    ///
    /// # Errors
    /// [`SaveError::Broken`] when the file was unreadable (overwriting it
    /// would lose whatever the user meant), else the write's error.
    pub fn save(&self, path: &Path) -> Result<(), SaveError> {
        if self.broken {
            return Err(SaveError::Broken {
                path: path.to_path_buf(),
                problem: self.problems.first().cloned().unwrap_or_default(),
            });
        }
        let text = self.render().map_err(|e| SaveError::Io {
            path: path.to_path_buf(),
            source: io::Error::other(e),
        })?;
        let io_err = |source| SaveError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io_err)?;
        }
        crate::fs::write_atomic(path, text.as_bytes()).map_err(io_err)
    }
}

/// Why `features.toml` was not written.
#[derive(Debug)]
pub enum SaveError {
    /// The file can't be read or parsed; it is left for the user to fix.
    Broken {
        /// The file.
        path: PathBuf,
        /// Why it can't be read.
        problem: String,
    },
    /// Creating the directory or writing the file failed.
    Io {
        /// The file.
        path: PathBuf,
        /// What failed.
        source: io::Error,
    },
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Broken { path, problem } => write!(
                f,
                "{problem}. Fix or remove {} first; nothing was changed",
                path.display()
            ),
            Self::Io { path, source } => {
                write!(f, "could not write {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Broken { .. } => None,
            Self::Io { source, .. } => Some(source),
        }
    }
}

/// The off tools in `[features]`, and a problem for every line ignored.
fn read_entries(entries: &toml::Table) -> (BTreeSet<&'static str>, Vec<String>) {
    let mut off = BTreeSet::new();
    let mut problems = Vec::new();
    for (key, value) in entries {
        let Some(feature) = find(key) else {
            problems.push(format!(
                "features.toml: `{key}` is not a tool this beagle knows; ignored"
            ));
            continue;
        };
        match value {
            toml::Value::Boolean(true) => {}
            toml::Value::Boolean(false) if feature.core => problems.push(format!(
                "features.toml: `{key}` is core and always on; `{key} = false` is ignored"
            )),
            toml::Value::Boolean(false) => {
                off.insert(feature.id);
            }
            _ => problems.push(format!(
                "features.toml: `{key}` must be true or false; {key} stays on"
            )),
        }
    }
    (off, problems)
}

/// The file's text, `None` when it doesn't exist; bigger than
/// [`MAX_BYTES`] is an error.
fn read_capped(path: &Path) -> io::Result<Option<String>> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() > MAX_BYTES => Err(io::Error::other(format!(
            "{} bytes is more than the {MAX_BYTES} allowed",
            meta.len()
        ))),
        Ok(_) => crate::fs::read_optional(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
