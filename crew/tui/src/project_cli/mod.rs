//! `beagle crew project add|set|unset|show`: the manager (or the user)
//! adds and changes `[projects.<slug>]` in crew.toml through crew, which
//! checks every change and keeps the file as written (`edit.rs`). Only
//! `repo`, `dir` and `brains`: merge rights, roles, tool rules and limits
//! stay the user's, edited by hand.
//!
//! ```text
//! words ─▶ parse (pure) ─▶ Args { op, --config }
//! run ─▶ authority::caller() ─▶ Target { crew.toml, state, actor, now }
//!     ├─ show [<slug>] ─▶ allowed? ─▶ config::parse ─▶ [projects.*] as TOML
//!     └─ add|set|unset ─▶ edit::change ─▶ the line, or every problem
//! ```

mod edit;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

pub use edit::{allowed, brain_list, change, Change, Target};

use crate::cli::Command;
use crate::config::{self, Project};
use crate::{authority, ports, state, system, PROGRAM};

/// `beagle crew project --help`.
pub(crate) const HELP: &str = "\
beagle crew project add <slug> [--repo OWNER/NAME] [--dir PATH] [--brains a,b]
beagle crew project set <slug> <repo|dir|brains> <value>
beagle crew project unset <slug> <repo|dir|brains>
beagle crew project show [<slug>]

Run by the user or the manager (never a lead) to add or change a
project's [projects.<slug>] in crew.toml. add needs --repo (crew clones
it into the work root) or --dir (a folder of yours, absolute or ~/…).
brains is a comma list of [[brains]] names; \"\" clears it. Crew checks
the whole new file as `config check` does and changes nothing unless it
passes; comments and layout are kept, and every change is audited
(config.project). merge_on_green, roles, tool rules and limits are the
user's to edit by hand.
";

/// `beagle crew project …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// What to do.
    pub op: Op,
    /// `--config` (the user's alone; see `authority`).
    pub config: Option<OsString>,
}

/// A `project` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `--help`.
    Help,
    /// `show [<slug>]`.
    Show(Option<String>),
    /// `add`, `set` or `unset`.
    Change(Change),
}

/// Parses the words after `project`.
pub(crate) fn parse(rest: &[OsString]) -> Result<Command, String> {
    let (mut config, mut help) = (None, false);
    let (mut repo, mut dir, mut brains) = (None, None, None);
    let mut words = Vec::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        let (flag, inline) = match text.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (text.clone(), None),
        };
        let slot = match flag.as_str() {
            "--help" | "-h" => {
                help = true;
                continue;
            }
            "--config" => {
                let v = match inline {
                    Some(v) => OsString::from(v),
                    None => it.next().cloned().ok_or("--config: needs a value")?,
                };
                if config.replace(v).is_some() {
                    return Err("--config: given twice".to_owned());
                }
                continue;
            }
            "--repo" => &mut repo,
            "--dir" => &mut dir,
            "--brains" => &mut brains,
            f if f.starts_with("--") => return Err(format!("project: unknown flag `{f}`")),
            _ => {
                words.push(text);
                continue;
            }
        };
        let v = match inline {
            Some(v) => v,
            None => it
                .next()
                .map(|a| a.to_string_lossy().into_owned())
                .ok_or(format!("{flag}: needs a value"))?,
        };
        if slot.replace(v).is_some() {
            return Err(format!("{flag}: given twice"));
        }
    }
    let op = if help {
        Op::Help
    } else {
        op(&words, repo, dir, brains.as_deref())?
    };
    Ok(Command::Project(Args { op, config }))
}

/// The verb and its words.
fn op(
    words: &[String],
    repo: Option<String>,
    dir: Option<String>,
    brains: Option<&str>,
) -> Result<Op, String> {
    let verb = words.first().map_or("", String::as_str);
    if verb != "add" && (repo.is_some() || dir.is_some() || brains.is_some()) {
        return Err("project: --repo, --dir and --brains go with `project add`".to_owned());
    }
    let owned = |s: &String| s.clone();
    Ok(match (verb, words.get(1..).unwrap_or_default()) {
        ("add", [slug]) => Op::Change(Change::Add {
            slug: owned(slug),
            repo,
            dir,
            brains: brains.map(brain_list).unwrap_or_default(),
        }),
        ("set", [slug, key, value]) => Op::Change(Change::Set {
            slug: owned(slug),
            key: owned(key),
            value: owned(value),
        }),
        ("unset", [slug, key]) => Op::Change(Change::Unset {
            slug: owned(slug),
            key: owned(key),
        }),
        ("show", []) => Op::Show(None),
        ("show", [slug]) => Op::Show(Some(owned(slug))),
        ("add", _) => {
            return Err(
                "project add: give one slug, e.g. `project add alpha --repo acme/widgets`"
                    .to_owned(),
            )
        }
        ("set", _) => return Err("project set: give <slug> <repo|dir|brains> <value>".to_owned()),
        ("unset", _) => return Err("project unset: give <slug> <repo|dir|brains>".to_owned()),
        ("show", _) => return Err("project show: give at most one slug".to_owned()),
        ("", _) => {
            return Err("project: expected add, set, unset or show (`project --help`)".to_owned())
        }
        (other, _) => {
            return Err(format!(
                "project: unknown command `{other}`; expected add, set, unset or show"
            ))
        }
    })
}

/// What `show` prints: `[projects.<slug>]` tables.
#[derive(serde::Serialize)]
struct Shown<'a> {
    projects: BTreeMap<&'a str, &'a Project>,
}

/// `project show [<slug>]`: the entries as TOML, read-only. Works on a
/// crew.toml that parses but doesn't validate.
pub fn show(t: &Target<'_>, slug: Option<&str>) -> Result<String, Vec<String>> {
    allowed(t, slug.unwrap_or_default(), "show").map_err(|e| vec![e])?;
    let text = std::fs::read_to_string(t.path).map_err(|e| vec![format!("read: {e}")])?;
    let config = config::parse(&text)?;
    let projects: BTreeMap<&str, &Project> = match slug {
        Some(s) => {
            let p = config
                .projects
                .get(s)
                .ok_or_else(|| vec![format!("no [projects.{s}] in crew.toml")])?;
            BTreeMap::from([(s, p)])
        }
        None => config
            .projects
            .iter()
            .map(|(k, v)| (k.as_str(), v))
            .collect(),
    };
    if projects.is_empty() {
        return Ok("# no [projects.*] in crew.toml\n".to_owned());
    }
    toml::to_string(&Shown { projects }).map_err(|e| vec![format!("print: {e}")])
}

/// Runs a parsed `project` command on the real crew.toml and state.
pub(crate) fn run(args: Args, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    if args.op == Op::Help {
        let _ = out.write_all(HELP.as_bytes());
        return ExitCode::SUCCESS;
    }
    let Some(path) = args.config.map(PathBuf::from).or_else(config::default_path) else {
        let _ = writeln!(
            err,
            "{PROGRAM}: no config folder ($HOME is unset); pass --config"
        );
        return ExitCode::FAILURE;
    };
    let Some(root) = state::StateDir::default_root() else {
        let _ = writeln!(err, "{PROGRAM}: no state folder ($HOME is unset)");
        return ExitCode::FAILURE;
    };
    let state = state::StateDir::new(root);
    let target = Target {
        path: &path,
        state: &state,
        actor: authority::caller(),
        now: ports::Host::now(&system::RealHost),
    };
    let result = match &args.op {
        Op::Show(slug) => show(&target, slug.as_deref()),
        Op::Change(c) => change(&target, c).map(|line| line + "\n"),
        Op::Help => Ok(String::new()),
    };
    match result {
        Ok(text) => {
            let _ = out.write_all(text.as_bytes());
            ExitCode::SUCCESS
        }
        Err(problems) => {
            for p in &problems {
                let _ = writeln!(err, "{PROGRAM}: {}: {p}", path.display());
            }
            if matches!(args.op, Op::Change(_)) {
                let _ = writeln!(err, "{PROGRAM}: {}: left unchanged", path.display());
            }
            ExitCode::FAILURE
        }
    }
}
