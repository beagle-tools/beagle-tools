//! `beagle crew rules apply`: a lead (or the manager, or the user) writes
//! a rule file's body, and its `docs` key, with the user's relayed
//! approval. The header's authority keys (`match`, `merge`, `admin`,
//! `gh_user`, `git_name`, `git_email`) stay the user's: a new file that
//! changes any of them is refused.
//!
//! ```text
//! args ─▶ who? (lead: its own project; manager/user: --project; watcher, sweep: no)
//!   ─▶ locks/rules-apply.lock (held through the audit line)
//!   ─▶ file name in the rules folder ─▶ body file (no `+++`) ─▶ --docs valid
//!   ─▶ approval::approval(ledger, code, project, now)
//!   ─▶ no earlier written `rules.apply` with this code and file
//!   ─▶ read (through a symlink) ─▶ parse old ─▶ rewrite::rewrite ─▶ parse new
//!   ─▶ authority keys identical? ─▶ rewrite::write (backup, temp, rename)
//!   ─▶ audit `rules.apply` (ok with `written`, or refused with the reason)
//! ```

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::json;

use super::approval::approval;
use super::rewrite::{changed_lines, rewrite, write, Docs};
use super::{parse, valid_docs, RuleFile, MAX_FILE};
use crate::cli::Command;
use crate::lead::{Actor, Crew, Report};
use crate::relay::ledger;

/// `beagle crew rules apply --help`.
pub(crate) const HELP: &str = "\
beagle crew rules apply <file.md> --body <path> --approved <code>
                        [--docs <folder> | --no-docs] [--project <slug>]

Replaces the body of the rule file <file.md> in the rules folder with the
text of <path>, and sets (--docs) or removes (--no-docs) its `docs` key;
every other header line stays byte for byte. Only with the user's
approval: <code> is a block's code the user answered in the manager chat
(relayed by crew, within 7 days, for this project) with an answer that
starts with \"yes\" or says \"approve\". Each approval applies once per
file. A lead applies for its own
project; the manager or the user names it with --project. match, merge,
admin, gh_user, git_name and git_email can't change this way. The old
file is kept beside it as <file.md>.bak-<unix>; audited as rules.apply.
";

/// `rules apply …`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Args {
    /// `--help`.
    pub help: bool,
    /// The rule file's name (`widgets.md`).
    pub file: String,
    /// `--body`: the file holding the new body.
    pub body: PathBuf,
    /// `--approved`: the code the user answered (lower-cased).
    pub approved: String,
    /// `--docs` / `--no-docs`.
    pub docs: Docs,
    /// `--project`.
    pub project: Option<String>,
}

/// Parses the words after `rules apply`.
pub(crate) fn parse_args(rest: &[OsString]) -> Result<Command, String> {
    let mut a = Args::default();
    let (mut file, mut body, mut code, mut docs, mut project) = (None, None, None, None, None);
    let mut no_docs = false;
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        let (flag, inline) = match text.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (text.clone(), None),
        };
        let slot = match flag.as_str() {
            "--help" | "-h" => {
                a.help = true;
                continue;
            }
            "--no-docs" => {
                no_docs = true;
                continue;
            }
            "--body" => &mut body,
            "--approved" => &mut code,
            "--docs" => &mut docs,
            "--project" => &mut project,
            f if f.starts_with('-') => return Err(format!("rules apply: unknown flag `{f}`")),
            _ => {
                if file.replace(text).is_some() {
                    return Err("rules apply: give one rule file".to_owned());
                }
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
    if a.help {
        return Ok(Command::RulesApply(a));
    }
    let usage = "rules apply: give <file.md> --body <path> --approved <code>";
    a.file = file.ok_or(usage)?;
    a.body = PathBuf::from(body.ok_or(usage)?);
    a.approved = code.ok_or(usage)?.trim().to_ascii_lowercase();
    a.docs = match (docs, no_docs) {
        (Some(_), true) => return Err("rules apply: --docs and --no-docs don't go together".into()),
        (Some(d), false) => Docs::Set(d),
        (None, true) => Docs::Remove,
        (None, false) => Docs::Keep,
    };
    a.project = project;
    Ok(Command::RulesApply(a))
}

/// Runs `rules apply` with the real crew.toml, state and ports.
pub(crate) fn run(a: &Args, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    if a.help {
        let _ = out.write_all(HELP.as_bytes());
        return ExitCode::SUCCESS;
    }
    crate::lifecycle(None, out, err, |crew| crew.rules_apply(a))
}

impl Crew<'_> {
    /// `beagle crew rules apply`: writes the new body (and `docs`) into
    /// the rule file, or changes nothing and says why. Audited as
    /// `rules.apply` either way, under `locks/rules-apply.lock` so the
    /// one-apply-per-approval check sees every earlier apply.
    pub fn rules_apply(&self, a: &Args) -> Result<Report, String> {
        let project = self.apply_project(a.project.as_deref());
        let lock = self
            .state
            .lock("rules-apply")
            .map_err(|e| format!("lock rules-apply: {e}"));
        let result = project.as_deref().map_err(Clone::clone).and_then(|p| {
            lock.as_ref().map_err(Clone::clone)?;
            self.apply_approved(a, p)
        });
        let mut detail = json!({ "file": a.file, "code": a.approved });
        match &result {
            Ok(done) => {
                detail["docs"] = json!(done.docs);
                detail["old_sha256"] = json!(done.old_sha256);
                detail["new_sha256"] = json!(done.new_sha256);
                detail["body_chars"] = json!(done.body_chars);
                detail["written"] = json!(done.written);
            }
            Err(e) => detail["reason"] = json!(e),
        }
        let outcome = if result.is_ok() { "ok" } else { "refused" };
        let project = project.unwrap_or_default();
        self.audit("rules.apply", &project, None, outcome, detail);
        result.map(|d| d.report)
    }

    /// The project the approval must be for: a lead's own (a `--project`
    /// naming another is refused), else `--project`.
    fn apply_project(&self, asked: Option<&str>) -> Result<String, String> {
        let project = match self.actor {
            Actor::Watcher | Actor::Sweep => {
                return Err(format!(
                    "a {} may not run `beagle crew rules apply`",
                    self.actor.as_str()
                ))
            }
            Actor::Lead => {
                let own = self
                    .brain_caller()
                    .map_err(|_| "no lead found for this session".to_owned())?
                    .project;
                match asked {
                    Some(a) if a != own => {
                        return Err(format!(
                            "--project {a}: a lead applies rules only for its own project, {own}"
                        ))
                    }
                    _ => own,
                }
            }
            Actor::Manager | Actor::User => asked
                .ok_or("give --project <slug>: the project whose block the user approved")?
                .to_owned(),
        };
        crate::names::check_slug(&project)?;
        Ok(project)
    }

    /// Every check, then the write. `Err` leaves the file as it was.
    fn apply_approved(&self, a: &Args, project: &str) -> Result<Applied, String> {
        check_name(&a.file)?;
        let body = read_body(&a.body)?;
        if let Docs::Set(d) = &a.docs {
            if !valid_docs(d) {
                return Err(format!(
                    "--docs `{d}`: a folder inside the repo, relative to its root (letters, \
                     digits, `.`, `_`, `-`, ` `, `/`; no `..`)"
                ));
            }
        }
        let now = self.host.now();
        let entries = ledger::read(&self.state);
        let approved = approval(&entries, &a.approved, project, now)?;
        if already_applied(&self.state, &a.approved, &a.file) {
            return Err(format!(
                "code {} already applied to {}; ask the user for a new approval",
                a.approved, a.file
            ));
        }
        let dir = super::dir(self.config, self.config_path);
        let path = dir.join(&a.file);
        if std::fs::symlink_metadata(&path).is_err() {
            return Err(format!("no rule file {} in {}", a.file, dir.display()));
        }
        let real = std::fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let old_text = read_capped(&real)?;
        let old = parse(&a.file, &old_text)
            .map_err(|e| format!("{}: {e}; the user fixes it by hand", a.file))?;
        let new_text = rewrite(&old_text, &a.docs, &body)?;
        let new = parse(&a.file, &new_text).map_err(|e| format!("the new {}: {e}", a.file))?;
        if new_text.len() as u64 > MAX_FILE {
            return Err(format!(
                "the new {} is {} bytes; at most {MAX_FILE}",
                a.file,
                new_text.len()
            ));
        }
        same_authority(&old, &new, &a.docs)?;
        let mut done = Applied {
            report: Vec::new(),
            docs: new.docs.clone(),
            old_sha256: crate::prompts::sha256_hex(&old_text),
            new_sha256: crate::prompts::sha256_hex(&new_text),
            body_chars: new.body.chars().count(),
            written: false,
        };
        if new_text == old_text {
            done.report.push(format!(
                "{}: already says that; nothing written",
                path.display()
            ));
            return Ok(done);
        }
        let backup = write(&real, &old_text, &new_text, now)?;
        done.written = true;
        done.report = report(&path, &old, &new, &backup, &approved.at);
        Ok(done)
    }
}

/// A successful apply: what to print and audit.
struct Applied {
    report: Report,
    docs: Option<String>,
    old_sha256: String,
    new_sha256: String,
    body_chars: usize,
    /// False for a no-op (the file already said it): the approval is
    /// still unused.
    written: bool,
}

/// Whether an earlier `rules apply` wrote `file` with `code`: each
/// approval applies once per file (a no-op apply doesn't count).
fn already_applied(state: &crate::state::StateDir, code: &str, file: &str) -> bool {
    crate::audit::read(state).iter().any(|l| {
        l.action == "rules.apply"
            && l.result == "ok"
            && l.detail["code"] == code
            && l.detail["file"] == file
            && l.detail["written"] != false
    })
}

/// A plain file name in the rules folder: `<name>.md`, no `/`, not hidden.
fn check_name(file: &str) -> Result<(), String> {
    let stem = file.strip_suffix(".md").unwrap_or_default();
    if stem.is_empty() || file.contains(['/', '\\', '\0']) || file.starts_with('.') {
        return Err(format!(
            "`{file}`: give a rule file's name in the rules folder, like `widgets.md`"
        ));
    }
    Ok(())
}

/// The body file's text: at most [`MAX_FILE`] bytes, no `+++` header.
fn read_body(path: &Path) -> Result<String, String> {
    let text = read_capped(path)?;
    let start = text.trim_start_matches('\u{feff}').trim_start();
    if start.starts_with("+++") {
        return Err(format!(
            "--body {}: starts with `+++`; give only the body (the header is the user's)",
            path.display()
        ));
    }
    Ok(text)
}

/// `path`'s text, refused over [`MAX_FILE`] bytes.
fn read_capped(path: &Path) -> Result<String, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if len > MAX_FILE {
        return Err(format!(
            "{}: {len} bytes; at most {MAX_FILE}",
            path.display()
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Refuses a new file whose `match`, `merge`, `admin` or identity differ
/// from the old one's, or whose `docs` isn't what was asked.
fn same_authority(old: &RuleFile, new: &RuleFile, docs: &Docs) -> Result<(), String> {
    let keys = [
        ("match", old.pattern != new.pattern),
        ("merge", old.merge != new.merge),
        ("admin", old.admin != new.admin),
        ("gh_user, git_name, git_email", old.identity != new.identity),
    ];
    if let Some((k, _)) = keys.iter().find(|(_, changed)| *changed) {
        return Err(format!(
            "the new file changes {k}; header keys other than docs are the user's to edit"
        ));
    }
    let want = match docs {
        Docs::Keep => old.docs.clone(),
        Docs::Set(d) => Some(d.trim_end_matches('/').to_owned()),
        Docs::Remove => None,
    };
    if new.docs != want {
        return Err("the header's docs line couldn't be changed; the user edits it".to_owned());
    }
    Ok(())
}

/// What `rules apply` prints: the change, the lines added and removed
/// (at most 12), the backup and the approval.
fn report(path: &Path, old: &RuleFile, new: &RuleFile, backup: &Path, at: &str) -> Report {
    let (added, removed) = changed_lines(&old.body, &new.body);
    let docs = |d: &Option<String>| d.as_deref().map_or("none".to_owned(), |d| format!("{d}/"));
    let mut lines = vec![format!(
        "{}: body replaced (+{} -{} lines, {} chars); docs: {}",
        path.display(),
        added.len(),
        removed.len(),
        new.body.chars().count(),
        if old.docs == new.docs {
            docs(&new.docs)
        } else {
            format!("{} → {}", docs(&old.docs), docs(&new.docs))
        }
    )];
    let diff: Vec<String> = removed
        .iter()
        .map(|l| format!("- {l}"))
        .chain(added.iter().map(|l| format!("+ {l}")))
        .collect();
    for l in diff.iter().take(12) {
        lines.push(format!("  {}", crate::names::clean(l, 200)));
    }
    if diff.len() > 12 {
        lines.push(format!("  … {} more changed lines", diff.len() - 12));
    }
    lines.push(format!("backup: {}", backup.display()));
    lines.push(format!(
        "approved by the user's answer relayed at {at}. Tool rules follow the file at \
         once; the prompt's rules reach a lead at its next start or `--fresh`"
    ));
    lines
}
