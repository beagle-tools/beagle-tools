//! Markdown files with a TOML header between `+++` lines:
//!
//! ```text
//! +++
//! title = "Globex"
//! tag = "proposal"
//! +++
//!
//! The body, in markdown.
//! ```
//!
//! A file without a header is all body.

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::Result;

const FENCE: &str = "+++";

/// Splits `text` into its raw header (without the fences) and its body.
/// No header (or an unclosed one) gives `None` and the whole text.
#[must_use]
pub fn split(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text
        .strip_prefix("+++\r\n")
        .or_else(|| text.strip_prefix("+++\n"))
    else {
        return (None, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == FENCE {
            let header = &rest[..offset];
            let body = &rest[offset + line.len()..];
            return (Some(header), body.trim_start_matches(['\r', '\n']));
        }
        offset += line.len();
    }
    (None, text)
}

/// Parses `text`'s header as `T` (the default when there is none).
///
/// # Errors
/// The TOML error when the header does not parse.
pub fn parse<T: DeserializeOwned + Default>(
    text: &str,
) -> std::result::Result<(T, &str), toml::de::Error> {
    match split(text) {
        (Some(header), body) => Ok((toml::from_str(header)?, body)),
        (None, body) => Ok((T::default(), body)),
    }
}

/// Renders a header and a body as one file.
///
/// # Errors
/// [`crate::Error::SerializeToml`] (only on programmer error).
pub fn render<T: Serialize>(header: &T, body: &str) -> Result<String> {
    let toml = toml::to_string(header)?;
    let body = body.trim_start_matches(['\r', '\n']);
    Ok(format!("{FENCE}\n{toml}{FENCE}\n\n{body}"))
}

#[cfg(test)]
#[path = "tests/front.rs"]
mod tests;
