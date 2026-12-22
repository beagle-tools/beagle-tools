//! The new text of a rule file for `beagle crew rules apply`, and writing
//! it: the header kept byte for byte but its `docs` line, a new body, a
//! backup beside the file, then a temp file renamed over it.
//!
//! ```text
//! old text ─▶ +++ … +++ (each line kept; `docs` set, removed or kept) ─▶ new body
//! write ─▶ <file>.bak-<unix> (its mode) ─▶ .<file>.<pid>.tmp (its mode) ─▶ rename
//! ```

use std::fs::{self, OpenOptions, Permissions};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What `rules apply` does to the header's `docs` key.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Docs {
    /// Neither flag: as it is.
    #[default]
    Keep,
    /// `--docs <folder>`.
    Set(String),
    /// `--no-docs`.
    Remove,
}

/// `old` (a rule file that parses) with its header's `docs` line changed
/// per `docs`, every other header byte as it was, and `body` (trimmed)
/// after the closing `+++` line and one blank line.
pub fn rewrite(old: &str, docs: &Docs, body: &str) -> Result<String, String> {
    let (bom, rest) = match old.strip_prefix('\u{feff}') {
        Some(r) => ("\u{feff}", r),
        None => ("", old),
    };
    let open = ["+++\r\n", "+++\n"]
        .into_iter()
        .find(|o| rest.starts_with(o))
        .ok_or("the file must start with a `+++` line")?;
    let new_docs = match docs {
        Docs::Set(d) => Some(format!("docs = \"{d}\"\n")),
        Docs::Keep | Docs::Remove => None,
    };
    let mut out = format!("{bom}{open}");
    let mut placed = false;
    let mut closing = None;
    for line in rest[open.len()..].split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "+++" {
            closing = Some(line);
            break;
        }
        if !docs_line(line) {
            out.push_str(line);
            continue;
        }
        match (docs, &new_docs) {
            (Docs::Keep, _) => out.push_str(line),
            (Docs::Set(_), Some(l)) if !placed => {
                out.push_str(l);
                placed = true;
            }
            _ => {}
        }
    }
    let closing = closing.ok_or("no closing `+++` line after the header")?;
    if let (false, Some(l)) = (placed, &new_docs) {
        out.push_str(l);
    }
    out.push_str(closing);
    if !closing.ends_with('\n') {
        out.push('\n');
    }
    let body = body.trim();
    // The user approves the text they can see: nothing hidden in it.
    if let Some(c) = body.chars().find(|&c| c != '\r' && super::hidden(c)) {
        return Err(format!(
            "the rules hold a hidden character, U+{:04X}; remove it",
            u32::from(c)
        ));
    }
    if !body.is_empty() {
        out.push('\n');
        out.push_str(body);
        out.push('\n');
    }
    Ok(out)
}

/// Whether a header line sets `docs` (`docs =`, `"docs" =`, `'docs' =`).
fn docs_line(line: &str) -> bool {
    let t = line.trim_start();
    ["docs", "\"docs\"", "'docs'"].iter().any(|k| {
        t.strip_prefix(k)
            .is_some_and(|r| r.trim_start().starts_with('='))
    })
}

/// Lines in `new` but not `old`, and in `old` but not `new`, each with
/// its count (as a multiset: a moved line is neither).
pub fn changed_lines(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
    fn minus(a: &str, b: &str) -> Vec<String> {
        let mut left: Vec<&str> = b.lines().collect();
        a.lines()
            .filter(|l| match left.iter().position(|x| x == l) {
                Some(i) => {
                    left.swap_remove(i);
                    false
                }
                None => true,
            })
            .map(str::to_owned)
            .collect()
    }
    (minus(new, old), minus(old, new))
}

/// Writes `new` over the rule file `real` (already resolved through any
/// symlink): first a backup of `old` beside it (`<name>.bak-<now>`, or
/// `-2`, `-3`… when taken), then a temp file in the same folder, both
/// with `real`'s mode, renamed over it. Returns the backup's path.
pub fn write(real: &Path, old: &str, new: &str, now: i64) -> Result<PathBuf, String> {
    let (Some(dir), Some(name)) = (real.parent(), real.file_name()) else {
        return Err(format!("{}: not a file", real.display()));
    };
    let name = name.to_string_lossy();
    let mode = fs::metadata(real)
        .map_err(|e| format!("{}: {e}", real.display()))?
        .permissions()
        .mode()
        & 0o7777;
    let mut backup = None;
    for n in 1..100 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = dir.join(format!("{name}.bak-{now}{suffix}"));
        match create(&path, mode, old) {
            Ok(()) => {
                backup = Some(path);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("backup {}: {e}", path.display())),
        }
    }
    let backup = backup.ok_or_else(|| format!("backup: too many backups of {name} at {now}"))?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    if let Err(e) = create(&tmp, mode, new) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write {}: {e}", tmp.display()));
    }
    fs::rename(&tmp, real).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("replace {}: {e}", real.display())
    })?;
    Ok(backup)
}

/// A new file at `path` holding `text`, with `mode` (whatever the umask).
fn create(path: &Path, mode: u32, text: &str) -> std::io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
        .and_then(|()| fs::set_permissions(path, Permissions::from_mode(mode)))
}
