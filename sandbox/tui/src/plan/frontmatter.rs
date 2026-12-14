//! The plan's frontmatter: `title`, the image choices `browser` and
//! `toolchains`, Claude's `model` and `effort`, and how the work looks on
//! GitHub: `branch_prefix` and `author`.

use super::check::{placeholders, Problem};

/// The toolchains `toolchains` takes, in the order an image tag lists them
/// (`sandbox/deploy/Containerfile.toolchains` installs each one a plan
/// names; the image's tag encodes the set, e.g. `beagle-sandbox-go-rust`).
pub const TOOLCHAINS: &[&str] = &["go", "pnpm", "python", "rust", "terraform"];

/// The levels `effort` takes: what `claude --effort` accepts.
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// Every key the frontmatter takes. Any other is refused, so a misspelt
/// or misplaced setting never runs silently with the default instead.
pub const KEYS: &[&str] = &[
    "title",
    "created",
    "browser",
    "toolchains",
    "model",
    "effort",
    "branch_prefix",
    "author",
];

/// The longest `model` taken.
const MODEL_MAX: usize = 200;

/// The frontmatter must parse as TOML, give the plan a `title` and hold
/// only [`KEYS`]; an optional `browser` must be a boolean, and an optional
/// `toolchains` a list of [`TOOLCHAINS`].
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
    problems.extend(
        table
            .keys()
            .filter(|k| !KEYS.contains(&k.as_str()))
            .map(|k| Problem::at(1, unknown_key(k))),
    );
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
    if let Err(e) = model_of(&table) {
        problems.push(Problem::at(1, format!("frontmatter: {e}")));
    }
    if let Err(e) = effort_of(&table) {
        problems.push(Problem::at(1, format!("frontmatter: {e}")));
    }
    if let Err(e) = author_of(&table) {
        problems.push(Problem::at(1, format!("frontmatter: {e}")));
    }
    if table.get("branch_prefix").is_some_and(|v| !v.is_str()) {
        problems.push(Problem::at(
            1,
            "frontmatter: `branch_prefix` must be a string such as \"feature/retry\"".to_owned(),
        ));
    }
    problems
}

/// Why `key` is refused. `login` gets where the login does go.
fn unknown_key(key: &str) -> String {
    if key == "login" {
        return "frontmatter: `login` is not a frontmatter key; name the login at the end of `## Repo` (`your-user/your-repo, base main, as <login>`)".to_owned();
    }
    format!(
        "frontmatter: unknown key `{key}`; it takes {}",
        KEYS.iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Who the run's commits are by, from the plan's `author`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    /// The name.
    pub name: String,
    /// The email.
    pub email: String,
}

/// The table's `author = "Name <email>"`: `None` when absent. `Err` when
/// it isn't that shape.
pub(super) fn author_of(table: &toml::Table) -> Result<Option<Author>, String> {
    let Some(value) = table.get("author") else {
        return Ok(None);
    };
    let shape = "`author` must be \"Name <email>\", e.g. \"Your Name <you@example.com>\"";
    let text = value.as_str().ok_or(shape)?.trim();
    let (name, rest) = text.split_once('<').ok_or(shape)?;
    let email = rest.strip_suffix('>').ok_or(shape)?.trim();
    let name = name.trim();
    let plain_name = !name.is_empty()
        && name.len() <= 100
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>'));
    let plain_email = email.len() <= 254
        && !email
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>'))
        && email.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty() && host.contains('.') && !host.contains('@')
        });
    if !plain_name || !plain_email {
        return Err(shape.to_owned());
    }
    Ok(Some(Author {
        name: name.to_owned(),
        email: email.to_owned(),
    }))
}

/// The table's `model`, passed to `claude -p --model`: `None` when absent.
/// `Err` when it isn't a plain model id or alias (letters, digits and
/// `-._:/[]@`, not starting with `-`).
pub(super) fn model_of(table: &toml::Table) -> Result<Option<String>, String> {
    let Some(value) = table.get("model") else {
        return Ok(None);
    };
    let model = value
        .as_str()
        .ok_or("`model` must be a string, a Claude model id or alias such as \"opus\"")?;
    if model.trim().is_empty() {
        return Err("`model` is empty; remove it to use Claude Code's default".to_owned());
    }
    let plain = model.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':' | '/' | '[' | ']' | '@')
    });
    if !plain || model.starts_with('-') || model.len() > MODEL_MAX {
        return Err(format!(
            "`model`: `{model}` isn't a model id or alias (letters, digits and -._:/[]@, at most {MODEL_MAX})"
        ));
    }
    Ok(Some(model.to_owned()))
}

/// The table's `effort`, passed to `claude -p --effort`: `None` when
/// absent. `Err` when it isn't one of [`EFFORTS`].
pub(super) fn effort_of(table: &toml::Table) -> Result<Option<String>, String> {
    let Some(value) = table.get("effort") else {
        return Ok(None);
    };
    let known = EFFORTS.join(", ");
    match value.as_str() {
        Some(e) if EFFORTS.contains(&e) => Ok(Some(e.to_owned())),
        Some(e) => Err(format!("`effort`: unknown `{e}`; use one of {known}")),
        None => Err(format!("`effort` must be a string, one of {known}")),
    }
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
        format!(
            "`toolchains` must be a list of {known} (the plan runs in an image with exactly those)"
        )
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
                "`toolchains`: unknown `{name}`; use any of {known}"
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
