//! Every name crew gives a thing (`crew/docs/design.md`, "Names"), derived
//! from scout so the same project always gets the same names.

/// The Rex session holding every crew window. Tests and drills set
/// `BEAGLE_CREW_REX_SESSION` (e.g. `crew-test-1a2b`) so they never touch
/// the real one.
pub const REX_SESSION: &str = "crew";

/// The env var that overrides [`REX_SESSION`].
pub const REX_SESSION_ENV: &str = "BEAGLE_CREW_REX_SESSION";

/// The scout store variables crew passes into every session it opens, so
/// the session's `beagle scout` calls use the store crew itself reads (a
/// test crew's temp store too, never the real one).
pub const SCOUT_ENV: [&str; 2] = ["BEAGLE_SCOUT_ROOT", "SCOUT_ROOT"];

/// `(name, value)` for each [`SCOUT_ENV`] variable `get` finds non-empty.
pub fn scout_env(get: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    SCOUT_ENV
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), get(k).filter(|v| !v.is_empty())?)))
        .collect()
}

/// The first window of a new crew session (the manager's, task 09).
pub const MANAGER_WINDOW: &str = "manager";

/// The manager's Claude name (its message address) in the user's crew.
pub use crate::prompts::MANAGER_NAME;

/// The manager's Claude name in the crew whose Rex session is `label`:
/// [`MANAGER_NAME`] for the user's crew, `crew-manager-<label>` for any
/// other (tests, dry runs). Claude names are global on the Mac, so a lead
/// in another crew never sends its notes to the user's manager.
pub fn manager_name(label: &str) -> String {
    if label == REX_SESSION {
        MANAGER_NAME.to_owned()
    } else {
        format!("{MANAGER_NAME}-{label}")
    }
}

/// Window labels are cut to this many characters.
pub const MAX_LABEL: usize = 48;

/// Between the project and the task in a window label (space, U+00B7,
/// space).
pub const SEPARATOR: &str = " · ";

/// The Rex session label to use: [`REX_SESSION_ENV`] when set to a valid
/// slug, else [`REX_SESSION`].
pub fn rex_session() -> String {
    std::env::var(REX_SESSION_ENV)
        .ok()
        .filter(|s| valid_slug(s))
        .unwrap_or_else(|| REX_SESSION.to_owned())
}

/// `^[a-z0-9][a-z0-9-]{0,39}$`: crew refuses any other project slug
/// rather than cut it, so two projects never share a name.
pub fn valid_slug(slug: &str) -> bool {
    crate::config::valid_slug(slug, 40)
}

/// Why `slug` can't have a lead, or `Ok`.
pub fn check_slug(slug: &str) -> Result<(), String> {
    if valid_slug(slug) {
        Ok(())
    } else {
        Err(format!(
            "`{slug}` is not a project slug crew can name (lowercase letters, digits and `-`, \
             at most 40, not starting with `-`)"
        ))
    }
}

/// A lead's Claude name: `lead-<project>`.
pub use crate::prompts::lead_name;

/// `text` made safe to show or pass on: terminal escape sequences, control
/// characters (newlines included: the result is one line) and bidi
/// overrides removed, whitespace runs collapsed, at most `max` characters.
/// For anything crew didn't write itself (scout titles, log lines, block
/// reasons, task ids) before it reaches a terminal, a window label or the
/// manager.
pub fn clean(text: &str, max: usize) -> String {
    let stripped: String = beagle_utils::events::strip_terminal(text)
        .chars()
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    beagle_utils::text::one_line(&stripped, max)
}

/// A lead's window label: `<project> · <NN> <task-slug>` for the current
/// task (a scout id like `03-add-retry`), else `<project> · idle`. At most
/// [`MAX_LABEL`] characters: the task slug is cut first and ends in `…`;
/// the project is never cut.
pub fn window_label(project: &str, task: Option<&str>) -> String {
    let task = task.map(|t| clean(t, 200));
    let tail = match task.as_deref() {
        None => "idle".to_owned(),
        Some(id) => match id.split_once('-') {
            Some((nn, slug)) if !nn.is_empty() && nn.bytes().all(|b| b.is_ascii_digit()) => {
                format!("{nn} {slug}")
            }
            _ => id.to_owned(),
        },
    };
    let head = format!("{project}{SEPARATOR}");
    let room = MAX_LABEL.saturating_sub(head.chars().count());
    if tail.chars().count() <= room {
        return head + &tail;
    }
    let cut: String = tail.chars().take(room.saturating_sub(1)).collect();
    format!("{head}{}…", cut.trim_end())
}

/// A retiring lead's label (task 08).
pub fn retiring_label(project: &str) -> String {
    format!("{project}{SEPARATOR}retiring")
}

/// Which task a project's lead is on, of its open tasks
/// `(id, status, changed)` (`changed`: when scout last wrote the task, RFC
/// 3339). A `working` task wins; else the `blocked` or `waiting` task changed
/// most recently, since that is the one the lead touched last (01 waiting on
/// a merge while the lead blocked 02 on an approval → 02). Ties, and tasks
/// with no time, go to working, then blocked, then the lowest number.
pub fn current_task<'a>(
    open: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a str>)>,
) -> Option<&'a str> {
    let number = |id: &str| id.split('-').next().and_then(|n| n.parse::<u32>().ok());
    let rank = |status: &str| match status {
        "working" => 2,
        "blocked" => 1,
        _ => 0,
    };
    let when = |t: Option<&str>| {
        t.and_then(|t| {
            time::OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).ok()
        })
    };
    open.into_iter()
        .max_by_key(|&(id, status, changed)| {
            (
                status == "working",
                when(changed),
                rank(status),
                std::cmp::Reverse((number(id).unwrap_or(u32::MAX), id)),
            )
        })
        .map(|(id, _, _)| id)
}
