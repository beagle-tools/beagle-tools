//! What `beagle features` prints: the table, the person's report of a
//! switch, and the JSON (`--json`, what `beagle serve` reads).

use std::process::ExitCode;

use beagle_utils::features::{self, Action, ErrorBody, ErrorDetail, Plan, Switches, FEATURES};

/// The `beagle features` table.
pub(super) fn table(switches: &Switches) -> String {
    let rows: Vec<[String; 4]> = FEATURES
        .iter()
        .map(|f| {
            let state = match (f.core, switches.is_on(f.id)) {
                (true, _) => "core",
                (false, true) => "on",
                (false, false) => "off",
            };
            let needs = f.needs.iter().map(|n| (*n).to_owned());
            let soft = f.uses.iter().map(|u| format!("·{u}"));
            let users = features::needed_by(f.id).chain(features::used_by(f.id));
            [
                f.id.to_owned(),
                state.to_owned(),
                needs.chain(soft).collect::<Vec<_>>().join(" "),
                users.map(|u| u.id).collect::<Vec<_>>().join(", "),
            ]
        })
        .collect();
    let head = ["TOOL", "STATE", "NEEDS", "USED BY"].map(str::to_owned);
    let width = |i: usize| {
        rows.iter()
            .chain([&head])
            .map(|r| r[i].chars().count())
            .max()
            .unwrap_or(0)
    };
    let (w0, w1, w2) = (width(0), width(1), width(2));
    let mut out = String::new();
    for r in std::iter::once(&head).chain(&rows) {
        let line = format!("{:w0$}  {:w1$}  {:w2$}  {}", r[0], r[1], r[2], r[3]);
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.push_str("(· = soft: works without it, but some parts need it)\n");
    out
}

/// The plan as steps for `--json`: its notes, the background steps
/// (`steps`), then one per switched tool.
pub(super) fn actions(plan: &Plan, steps: &[Action]) -> Vec<Action> {
    let word = if plan.on { "on" } else { "off" };
    let notes = plan.notes.iter().map(|n| Action {
        what: "note".to_owned(),
        ok: true,
        message: n.clone(),
    });
    let changes = plan.changes.iter().map(|f| Action {
        what: format!("{} {word}", f.id),
        ok: true,
        message: format!("{} is {word}", f.id),
    });
    notes.chain(steps.iter().cloned()).chain(changes).collect()
}

/// One background step as a line for a person (`→ …`, or `✗ …` with why).
#[must_use]
pub(super) fn step_line(a: &Action) -> String {
    if a.ok {
        format!("→ {} — {}", a.what, a.message)
    } else {
        format!("✗ {} — {}", a.what, a.message)
    }
}

/// What `on`/`off` prints for a person.
pub(super) fn report(plan: &Plan, dry_run: bool, steps: &[Action]) -> String {
    let word = if plan.on { "on" } else { "off" };
    let mut lines: Vec<String> = plan.notes.iter().map(|n| format!("→ {n}")).collect();
    lines.extend(steps.iter().map(step_line));
    let ids: Vec<&str> = plan.changes.iter().map(|f| f.id).collect();
    lines.push(if ids.is_empty() {
        "Nothing to change.".to_owned()
    } else if dry_run {
        format!(
            "Would turn {word}: {} (dry run, nothing changed)",
            ids.join(", ")
        )
    } else if plan.on {
        format!("✓ {} on.", ids.join(", "))
    } else {
        let verb = if ids.len() == 1 { "is" } else { "are" };
        format!(
            "✓ {} {verb} off. Data is kept.\n  Turn back on with `beagle features on {}`.",
            ids.join(", "),
            ids.join(" ")
        )
    });
    lines.join("\n") + "\n"
}

pub(super) fn print_json(value: &impl serde::Serialize) -> ExitCode {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("beagle features: could not write JSON: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Prints `message` (as an error body on stdout with `--json`, so the
/// caller always gets JSON) and returns `code`.
pub(super) fn fail(json: bool, error: &str, message: &str, code: ExitCode) -> ExitCode {
    if json {
        let body = ErrorBody {
            error: ErrorDetail {
                code: error.to_owned(),
                message: message.to_owned(),
            },
        };
        // The exit code already says it failed; a JSON error is extra.
        let _ = print_json(&body);
    }
    eprintln!("beagle features: {message}");
    code
}
