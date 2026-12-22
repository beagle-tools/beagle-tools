//! The crate-wide error type.

use std::io;
use std::path::PathBuf;

/// Every way this crate can fail.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// An I/O operation on a specific file or directory failed.
    #[error("i/o error at `{path}`: {source}")]
    Io {
        /// The file or directory being touched when the error occurred.
        path: PathBuf,
        /// The underlying OS error.
        #[source]
        source: io::Error,
    },

    /// Terminal setup, drawing, or event polling failed.
    #[error("terminal error: {0}")]
    Terminal(#[from] io::Error),

    /// A day was not a valid `YYYY-MM-DD` calendar date.
    #[error("invalid date `{0}`: expected YYYY-MM-DD")]
    InvalidDate(String),

    /// A collection or section name had characters outside the safe set.
    #[error(
        "invalid {kind} `{name}`: use lowercase letters, digits, `-`, `_` or `.` (not first), 1..=64 chars"
    )]
    InvalidName {
        /// `collection` or `section id`.
        kind: &'static str,
        /// What was given.
        name: String,
    },

    /// A TOML header failed to parse.
    #[error("failed to parse the header of `{path}`: {source}")]
    ParseToml {
        /// Path of the offending file.
        path: PathBuf,
        /// The TOML deserialization error.
        #[source]
        source: Box<toml::de::Error>,
    },

    /// A header failed to serialize (only on programmer error).
    #[error("failed to serialize header: {0}")]
    SerializeToml(#[from] toml::ser::Error),

    /// `--json` output failed to serialize (only on programmer error).
    #[error("failed to serialize JSON output: {0}")]
    SerializeJson(#[from] serde_json::Error),

    /// A collection that was asked for does not exist.
    #[error("no collection `{0}` (see `beagle digest list`)")]
    NoSuchCollection(String),

    /// A doc that was asked for does not exist.
    #[error("no digest for `{0}` on {1} (see `beagle digest list {0}`)")]
    NoSuchDoc(String, String),

    /// A collection has no docs at all.
    #[error("`{0}` has no digests yet — create one with `beagle digest new {0}`")]
    NoDocs(String),

    /// A file exceeded the size cap.
    #[error("`{path}` is {size} bytes, over the {limit}-byte limit; refusing to load")]
    FileTooLarge {
        /// Path of the oversized file.
        path: PathBuf,
        /// Actual size in bytes.
        size: u64,
        /// The enforced limit in bytes.
        limit: u64,
    },

    /// The config file could not be read or parsed.
    #[error(transparent)]
    Config(#[from] beagle_tui::ConfigError),

    /// The filesystem watcher could not be created or attached.
    #[error("filesystem watcher error: {0}")]
    Watch(#[from] notify::Error),

    /// A command was missing something it needs, or an external tool
    /// (opener, clipboard) failed.
    #[error("{tool}: {message}")]
    Tool {
        /// What failed.
        tool: &'static str,
        /// What went wrong.
        message: String,
    },
}

impl Error {
    /// Wraps an [`io::Error`] with the path being operated on.
    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl From<beagle_tui::ToolError> for Error {
    fn from(e: beagle_tui::ToolError) -> Self {
        Self::Tool {
            tool: e.tool,
            message: e.message,
        }
    }
}

/// Crate-wide result alias.
pub type Result<T> = std::result::Result<T, Error>;
