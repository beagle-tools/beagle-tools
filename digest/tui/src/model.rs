//! On-disk names and headers: days, collection and section names, and the
//! TOML headers of `overview.md` and the section files.
//!
//! Everything external is parsed here, at the boundary, into typed values;
//! past this module a [`Day`] or [`Name`] is proof its invariant holds.

use std::fmt;

use serde::{Deserialize, Serialize};
use time::macros::format_description;
use time::Date;

use crate::error::{Error, Result};

/// A doc's day — also its directory name (`YYYY-MM-DD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(Date);

impl Day {
    /// Parses a `YYYY-MM-DD` calendar date.
    ///
    /// # Errors
    /// [`Error::InvalidDate`] for anything else (including `2026-02-30`).
    pub fn parse(s: &str) -> Result<Self> {
        let fmt = format_description!("[year]-[month]-[day]");
        Date::parse(s.trim(), &fmt)
            .map(Self)
            .map_err(|_| Error::InvalidDate(s.to_owned()))
    }

    /// Wraps an already-valid date.
    #[must_use]
    pub fn from_date(date: Date) -> Self {
        Self(date)
    }

    /// A short label, e.g. `Tue 12-22`.
    #[must_use]
    pub fn short(self) -> String {
        let abbrev: String = self.weekday().chars().take(3).collect();
        format!(
            "{abbrev} {:02}-{:02}",
            u8::from(self.0.month()),
            self.0.day()
        )
    }

    /// The day of the week, e.g. `Tuesday`.
    #[must_use]
    pub fn weekday(self) -> String {
        self.0.weekday().to_string()
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = (self.0.year(), u8::from(self.0.month()), self.0.day());
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// A collection name or section id: also a file or directory name, so it
/// must be filesystem-safe. 1..=64 chars of `[a-z0-9_.-]`, not starting
/// with `.`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    /// Validates a collection name.
    ///
    /// # Errors
    /// [`Error::InvalidName`] when it breaks the rule above.
    pub fn collection(s: &str) -> Result<Self> {
        Self::new(s, "collection")
    }

    /// Validates a section id.
    ///
    /// # Errors
    /// [`Error::InvalidName`] when it breaks the rule above.
    pub fn section(s: &str) -> Result<Self> {
        Self::new(s, "section id")
    }

    fn new(s: &str, kind: &'static str) -> Result<Self> {
        let ok = (1..=64).contains(&s.len())
            && !s.starts_with('.')
            && s.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.')
            });
        if ok {
            Ok(Self(s.to_owned()))
        } else {
            Err(Error::InvalidName {
                kind,
                name: s.to_owned(),
            })
        }
    }

    /// The name as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The header of `overview.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverviewHeader {
    /// The day's headline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// When the doc was scaffolded (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
}

/// The header of `sections/<id>.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionHeader {
    /// The section's title.
    #[serde(default)]
    pub title: String,
    /// A short label such as a stage or status (`proposal`, `blocked`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// A URL `o` opens in the TUI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[cfg(test)]
#[path = "tests/model.rs"]
mod tests;
