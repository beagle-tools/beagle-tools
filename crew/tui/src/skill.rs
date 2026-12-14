//! The `/crew` agent skill, compiled into the binary from the repo's
//! `skills/crew/`, and `beagle crew skill install | status`, which copy it
//! to Claude Code's user-wide `~/.claude/skills/crew/` (`beagle setup`'s
//! `crew-skills` step runs `install`).
//!
//! A symlink at `~/.claude/skills/crew` (e.g. one made by
//! `scripts/skills/install.sh crew` into a checkout) is replaced by a
//! directory holding this binary's copy: the link itself is removed, never
//! written through, so the checkout it points at is left untouched. The
//! same goes for a symlinked file inside the directory.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::Command;
use crate::PROGRAM;

/// The skill's name, as typed after `/`.
pub const NAME: &str = "crew";

/// Every file of `skills/crew/`, as (path inside the skill folder, text at
/// build time). A test checks that the folder holds nothing else.
pub const FILES: &[(&str, &str)] = &[("SKILL.md", include_str!("../../../skills/crew/SKILL.md"))];

/// How the installed skill compares with this binary's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Nothing at `~/.claude/skills/crew`.
    Missing,
    /// `~/.claude/skills/crew` is a symlink (to this path); `install`
    /// replaces the link with a copy.
    Linked(PathBuf),
    /// A copy that differs from this binary's (or a symlinked file in it).
    Stale,
    /// Every file is a plain file identical to this binary's.
    Current,
}

/// `~/.claude/skills/crew` under `home`.
#[must_use]
pub fn dir(home: &Path) -> PathBuf {
    home.join(".claude").join("skills").join(NAME)
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Compares the installed skill under `home` with this binary's.
#[must_use]
pub fn status(home: &Path) -> Status {
    let dir = dir(home);
    let Ok(meta) = fs::symlink_metadata(&dir) else {
        return Status::Missing;
    };
    if meta.file_type().is_symlink() {
        return Status::Linked(fs::read_link(&dir).unwrap_or(dir));
    }
    let current = meta.is_dir()
        && FILES.iter().all(|(rel, text)| {
            let path = dir.join(rel);
            !is_symlink(&path) && fs::read_to_string(&path).is_ok_and(|t| t == *text)
        });
    if current {
        Status::Current
    } else {
        Status::Stale
    }
}

/// What [`install`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The skill folder written.
    pub dir: PathBuf,
    /// The symlink target it replaced, if the folder was a symlink.
    pub replaced_link: Option<PathBuf>,
}

/// Writes this binary's skill to `~/.claude/skills/crew/` under `home`.
/// A symlink there, or at a file inside it, is removed first (the link,
/// not what it points at); a plain file where the folder belongs is an
/// error, left alone.
///
/// # Errors
/// The I/O error, with the path, when a link can't be removed or a folder
/// or file can't be written.
pub fn install(home: &Path) -> Result<Installed, String> {
    let dir = dir(home);
    let fail = |path: &Path, e: io::Error| format!("{}: {e}", path.display());
    let mut replaced_link = None;
    if is_symlink(&dir) {
        replaced_link = Some(fs::read_link(&dir).map_err(|e| fail(&dir, e))?);
        fs::remove_file(&dir).map_err(|e| fail(&dir, e))?;
    } else if dir.exists() && !dir.is_dir() {
        return Err(format!(
            "{}: not a folder; move it away and run `beagle crew skill install` again",
            dir.display()
        ));
    }
    for (rel, text) in FILES {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| fail(parent, e))?;
        }
        if is_symlink(&path) {
            fs::remove_file(&path).map_err(|e| fail(&path, e))?;
        }
        fs::write(&path, text).map_err(|e| fail(&path, e))?;
    }
    Ok(Installed { dir, replaced_link })
}

/// `beagle crew skill …`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Skill {
    /// `install`: copy the skill to `~/.claude/skills/crew`.
    Install,
    /// `status`: whether the installed copy matches this binary's.
    Status,
}

/// The arguments after `skill`.
pub(crate) fn parse(rest: &[OsString]) -> Result<Command, String> {
    match rest.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>()[..] {
        [ref w] if w == "install" => Ok(Command::Skill(Skill::Install)),
        [ref w] if w == "status" => Ok(Command::Skill(Skill::Status)),
        _ => Err("skill: expected `skill install` or `skill status`".to_owned()),
    }
}

/// Runs `beagle crew skill install | status` against `$HOME`.
pub(crate) fn run(skill: Skill, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let Some(home) = beagle_utils::paths::home_dir() else {
        let _ = writeln!(err, "{PROGRAM}: $HOME is not set");
        return ExitCode::FAILURE;
    };
    run_in(skill, &home, out, err)
}

/// [`run`] for a given home (tests use a temp one).
pub(crate) fn run_in(
    skill: Skill,
    home: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    match skill {
        Skill::Install => match install(home) {
            Ok(done) => {
                if let Some(target) = &done.replaced_link {
                    let _ = writeln!(
                        out,
                        "Claude Code: replaced the symlink {} (→ {}) with a copy",
                        done.dir.display(),
                        target.display()
                    );
                }
                let _ = writeln!(
                    out,
                    "Claude Code: installed /{NAME} → {}",
                    done.dir.join("SKILL.md").display()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                let _ = writeln!(err, "{PROGRAM}: skill install: {e}");
                ExitCode::FAILURE
            }
        },
        Skill::Status => {
            let fix = "run `beagle crew skill install`";
            let state = match status(home) {
                Status::Current => "current".to_owned(),
                Status::Stale => format!("stale — {fix}"),
                Status::Missing => format!("not installed — {fix}"),
                Status::Linked(to) => format!("a symlink to {} — {fix}", to.display()),
            };
            let _ = writeln!(
                out,
                "Claude Code: /{NAME} {state} ({})",
                dir(home).display()
            );
            ExitCode::SUCCESS
        }
    }
}
