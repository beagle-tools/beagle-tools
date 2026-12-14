//! Small pure helpers behind manifest loading — split from `manifest.rs`
//! for file size. `parse_schedule` is re-exported there.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use cron::Schedule;
use serde::Deserialize;

use crate::paths::expand_tilde;
use crate::CoreError;

/// Parse a cron expression, accepting the standard 5-field form (the `cron`
/// crate wants 6/7 fields with seconds, so `0` seconds is prepended).
pub fn parse_schedule(expr: &str) -> Result<Schedule, CoreError> {
    let fields = expr.split_whitespace().count();
    let normalized = if fields == 5 {
        format!("0 {expr}")
    } else {
        expr.to_owned()
    };
    Schedule::from_str(&normalized).map_err(|e| CoreError::Schedule {
        expr: expr.to_owned(),
        message: e.to_string(),
    })
}

/// Raw YAML shape of an optional `project.yaml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProjectManifest {
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    feature: Option<String>,
}

/// `project.yaml`'s description and `feature:`.
pub(crate) fn load_project_meta(
    path: &Path,
    project: &str,
) -> Result<(Option<String>, Option<String>), CoreError> {
    let text = std::fs::read_to_string(path).map_err(|e| CoreError::io(path, e))?;
    let raw: RawProjectManifest =
        serde_yaml::from_str(&text).map_err(|e| CoreError::manifest(path, e.to_string()))?;
    if raw.kind != "Project" {
        return Err(CoreError::manifest(
            path,
            format!("kind must be Project, got {}", raw.kind),
        ));
    }
    if raw.name.as_ref().is_some_and(|n| n != project) {
        return Err(CoreError::manifest(
            path,
            format!("project name must match its directory name {project:?}"),
        ));
    }
    validate_feature(raw.feature.as_deref()).map_err(|m| CoreError::manifest(path, m))?;
    Ok((raw.description, raw.feature))
}

/// `feature:` names a beagle tool (`recap`, `tandem`, …): a slug. A name
/// no beagle knows is never off, so the job always runs.
pub(crate) fn validate_feature(feature: Option<&str>) -> Result<(), String> {
    feature.map_or(Ok(()), |f| {
        validate_slug(f).map_err(|m| format!("feature: {m}"))
    })
}

/// Tilde-expand and manifest-dir-resolve an optional path field.
pub(crate) fn resolve_opt(base: &Path, p: Option<&PathBuf>) -> Result<Option<PathBuf>, CoreError> {
    match p {
        None => Ok(None),
        Some(p) => Ok(Some(resolve_relative(base, &expand_tilde(p)?))),
    }
}

/// Resolve a manifest-relative path and require that it exists as a file.
/// `label` names the field in the error, e.g. `env_file not found: ...`.
pub(crate) fn resolve_existing_file(
    base: &Path,
    raw: Option<&PathBuf>,
    path: &Path,
    label: &str,
) -> Result<Option<PathBuf>, CoreError> {
    let resolved = resolve_opt(base, raw)?;
    if let Some(file) = &resolved {
        if !file.is_file() {
            return Err(CoreError::manifest(
                path,
                format!("{label} not found: {}", file.display()),
            ));
        }
    }
    Ok(resolved)
}

pub(crate) fn resolve_relative(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

pub(crate) fn validate_slug(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{name:?} must be a slug: lowercase letters, digits, and interior dashes only"
        ))
    }
}

pub(crate) fn dir_has_md(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|e| e.path().extension().is_some_and(|ext| ext == "md"))
    })
}

pub(crate) fn is_yaml(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "yaml" || e == "yml")
}

pub(crate) fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_field_cron_is_accepted() {
        assert!(parse_schedule("*/30 8-18 * * 1-5").is_ok());
        assert!(parse_schedule("not a cron").is_err());
    }

    #[test]
    fn slug_rules() {
        assert!(validate_slug("pr-babysitter").is_ok());
        assert!(validate_slug("Bad Name").is_err());
        assert!(validate_slug("-lead").is_err());
        assert!(validate_slug("").is_err());
    }
}
