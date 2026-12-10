//! The plan's frontmatter: `title`, and the image choices `browser` and
//! `toolchains`.

use super::check::{placeholders, Problem};

/// The languages `toolchains` takes. One image holds them all
/// (`sandbox/deploy/Containerfile.toolchains`).
pub const TOOLCHAINS: &[&str] = &["rust", "python"];

/// The frontmatter must parse as TOML and give the plan a `title`; an
/// optional `browser` must be a boolean, and an optional `toolchains` a
/// list of [`TOOLCHAINS`].
pub(super) fn problems(frontmatter: Option<&str>) -> Vec<Problem> {
    let Some(source) = frontmatter else {
        return vec![Problem::at(
            1,
            "frontmatter: missing; the plan must start with TOML between `+++` lines holding `title = \"…\"`".to_owned(),
        )];
    };
    let table = match source.parse::<toml::Table>() {
        Ok(table) => table,
        Err(e) => {
            return vec![Problem::at(
                1,
                format!("frontmatter: not valid TOML: {}", e.message()),
            )]
        }
    };
    let mut problems = title_problems(&table);
    match table.get("browser") {
        None | Some(toml::Value::Boolean(_)) => {}
        Some(_) => problems.push(Problem::at(
            1,
            "frontmatter: `browser` must be `true` or `false` (true runs the plan in the browser image)"
                .to_owned(),
        )),
    }
    if let Err(e) = toolchains_of(&table) {
        problems.push(Problem::at(1, format!("frontmatter: {e}")));
    }
    problems
}

/// The table's `toolchains`: empty when absent. `Err` when it isn't a list
/// of known languages.
pub(super) fn toolchains_of(table: &toml::Table) -> Result<Vec<String>, String> {
    let known = TOOLCHAINS
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let shape = || {
        format!("`toolchains` must be a list of {known} (any of them runs the plan in the toolchains image, which has both)")
    };
    let Some(value) = table.get("toolchains") else {
        return Ok(Vec::new());
    };
    let items = value.as_array().ok_or_else(shape)?;
    let mut out = Vec::new();
    for item in items {
        let name = item.as_str().ok_or_else(shape)?;
        if !TOOLCHAINS.contains(&name) {
            return Err(format!(
                "`toolchains`: unknown `{name}`; the image has {known}"
            ));
        }
        out.push(name.to_owned());
    }
    Ok(out)
}

/// The frontmatter's `title`: a string, not empty, no placeholder.
fn title_problems(table: &toml::Table) -> Vec<Problem> {
    match table.get("title") {
        Some(toml::Value::String(title)) if title.trim().is_empty() => {
            vec![Problem::at(1, "frontmatter: `title` is empty".to_owned())]
        }
        Some(toml::Value::String(title)) => placeholders(title)
            .into_iter()
            .map(|p| {
                Problem::at(
                    1,
                    format!("frontmatter: `title` still holds placeholder text {p}"),
                )
            })
            .collect(),
        Some(_) => vec![Problem::at(
            1,
            "frontmatter: `title` must be a string".to_owned(),
        )],
        None => vec![Problem::at(1, "frontmatter: `title` is missing".to_owned())],
    }
}
