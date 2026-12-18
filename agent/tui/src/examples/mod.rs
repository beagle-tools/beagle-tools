//! `agentctl examples list|install` — the example projects in
//! `agent/examples/`, compiled into the binary ([`files`]) so a brew install
//! can install one without a checkout.
//!
//! The examples' manifests name their scripts as
//! `~/.config/agentd/manifests/<name>/scripts/…`, recap's writer may only
//! edit `~/recaps/**` and `~/.local/state/agentd/data/**`, and pr-review's
//! reviewer only the latter. When this machine
//! keeps any of those elsewhere (`$AGENTD_MANIFESTS_DIR`,
//! `$AGENTD_STATE_DIR`/`$XDG_STATE_HOME`, a recap `root`), install rewrites
//! those lines to match ([`render`]); a recap store outside `~` also goes
//! into the writer's `add_dirs`, so its Grep checks may search it.

mod files;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use agent_core::paths;
use anyhow::{bail, Context, Result};

use crate::fmt::Table;
use files::FILES;

/// Where an install writes and what the rewritten lines should say.
#[derive(Debug)]
pub(crate) struct Target<'a> {
    /// The manifests root (`paths::manifests_dir`).
    pub manifests: &'a Path,
    /// `$HOME`, for writing paths under it as `~/…`.
    pub home: &'a Path,
    /// agentd's run data dir (`paths::data_dir`).
    pub data_dir: &'a Path,
    /// The recap store (`beagle recap path`), when known.
    pub recap_store: Option<&'a Path>,
}

/// The example names, sorted.
pub(crate) fn names() -> Vec<&'static str> {
    let set: BTreeSet<&str> = FILES
        .iter()
        .filter_map(|(path, _)| path.split_once('/').map(|(name, _)| name))
        .collect();
    set.into_iter().collect()
}

/// One example's files as `(path inside the example, contents)`.
fn files_of(name: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    FILES.iter().filter_map(move |(path, body)| {
        path.strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('/'))
            .map(|rel| (rel, *body))
    })
}

/// The `description:` of an example's project.yaml.
pub(crate) fn description(name: &str) -> String {
    files_of(name)
        .find(|(rel, _)| *rel == "project.yaml")
        .and_then(|(_, body)| serde_yaml::from_str::<serde_yaml::Value>(body).ok())
        .and_then(|v| v.get("description")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The jobs an example declares (`jobs/<job>/job-purpose.md`), sorted.
fn jobs(name: &str) -> Vec<&'static str> {
    let set: BTreeSet<&str> = files_of(name)
        .filter_map(|(rel, _)| rel.strip_prefix("jobs/")?.split_once('/').map(|(j, _)| j))
        .collect();
    set.into_iter().collect()
}

/// `examples list`.
pub fn list() {
    let mut table = Table::new(&["NAME", "DESCRIPTION"]);
    for name in names() {
        table.row(vec![name.to_owned(), description(name)]);
    }
    table.print();
    println!(
        "\ninstall one with `{} examples install <name>`",
        agent_core::ctl::name()
    );
}

/// `examples install <name> [--force]`: write the example into the
/// manifests root and print what to do next.
pub fn install(name: &str, force: bool) -> Result<()> {
    let manifests = paths::manifests_dir()?;
    let home = beagle_utils::paths::home_dir().context("HOME is not set")?;
    let data_dir = paths::data_dir()?;
    let store = if name == "recap" {
        recap_store(&home)
    } else {
        None
    };
    let target = Target {
        manifests: &manifests,
        home: &home,
        data_dir: &data_dir,
        recap_store: store.as_deref(),
    };
    let dest = install_into(name, force, &target)?;
    // Only a daemon serving this state dir starts these runs.
    let daemon_up = agent_core::daemon::status().is_running();
    print!(
        "{}",
        next_steps(
            name,
            &shell_path(&dest, &home),
            agent_core::ctl::name(),
            daemon_up
        )
    );
    Ok(())
}

/// The recap store as `beagle recap path` resolves it from `~` (the recap
/// job's workdir). `None` when beagle is missing or fails: the recap gate
/// then reports a mismatch with the exact line to fix.
fn recap_store(home: &Path) -> Option<PathBuf> {
    let out = Command::new("beagle")
        .args(["recap", "path"])
        .current_dir(home)
        .output()
        .ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    let path = path.trim();
    (out.status.success() && path.starts_with('/')).then(|| PathBuf::from(path))
}

/// Write example `name` to `<manifests>/<name>/`, returning that folder.
/// Refuses an existing folder unless `force`, which overwrites the
/// example's files and leaves any others alone.
pub(crate) fn install_into(name: &str, force: bool, target: &Target<'_>) -> Result<PathBuf> {
    if !names().contains(&name) {
        bail!(
            "no example {name:?}; the examples are: {}",
            names().join(", ")
        );
    }
    let dest = target.manifests.join(name);
    if dest.exists() && !force {
        bail!(
            "{} already exists; pass --force to overwrite the example's files in it",
            dest.display()
        );
    }
    for (rel, body) in files_of(name) {
        let path = dest.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        std::fs::write(&path, render(name, rel, body, target))
            .with_context(|| format!("writing {}", path.display()))?;
        if rel.starts_with("scripts/") {
            make_executable(&path)?;
        }
    }
    Ok(dest)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("chmod {}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

/// One file's contents as installed: the manifests' script paths point at
/// where it actually lands, and the model steps may edit the data dir (and
/// recap's writer the store) this machine uses.
pub(crate) fn render(name: &str, rel: &str, body: &str, target: &Target<'_>) -> String {
    let mut out = body.to_owned();
    if Path::new(rel).extension().is_none_or(|ext| ext != "yaml") {
        return out;
    }
    let stock = format!("~/.config/agentd/manifests/{name}/");
    let actual = format!("{}/", shell_path(&target.manifests.join(name), target.home));
    if stock != actual {
        out = out.replace(&stock, &actual);
    }
    let data = edit_rule(target.data_dir, target.home);
    out = out.replace("Edit(~/.local/state/agentd/data/**)", &data);
    if name == "recap" && rel == "recap-write.yaml" {
        if let Some(store) = target.recap_store {
            out = out.replace("Edit(~/recaps/**)", &edit_rule(store, target.home));
            if !store.starts_with(target.home) {
                out = out.replacen("# add_dirs:\n", &store_add_dir(store), 1);
            }
        }
    }
    out
}

/// The live `add_dirs:` key (in place of the commented-out one, so its
/// commented examples still belong to it) listing a recap store outside
/// `~`: Claude Code only lets Grep and `grep` search the workdir (`~`) and
/// `add_dirs`, and the writer checks the store with them.
fn store_add_dir(store: &Path) -> String {
    let path = store.display().to_string();
    let scalar = serde_yaml::to_string(&path).map_or_else(
        |_| format!("'{}'", path.replace('\'', "''")),
        |s| s.trim_end().to_owned(),
    );
    format!("add_dirs:\n  - {scalar} # the recap store (outside ~), added by install\n")
}

/// A path as a manifest `command:` writes it: `~/…` under home, absolute
/// otherwise, single-quoted when it holds whitespace.
pub(crate) fn shell_path(path: &Path, home: &Path) -> String {
    let text = match path.strip_prefix(home) {
        Ok(rel) if !rel.as_os_str().is_empty() => format!("~/{}", rel.display()),
        _ => path.display().to_string(),
    };
    if text.contains(char::is_whitespace) {
        format!("'{}'", path.display())
    } else {
        text
    }
}

/// The Claude Code rule letting an agent write under `dir`: `~/…` under
/// home, `//abs/…` otherwise — the same form the recap gate checks for.
pub(crate) fn edit_rule(dir: &Path, home: &Path) -> String {
    match dir.strip_prefix(home) {
        Ok(rel) if !rel.as_os_str().is_empty() => format!("Edit(~/{}/**)", rel.display()),
        _ => format!("Edit(/{}/**)", dir.display()),
    }
}

/// What to do after installing `name` to `dest` (as the user would type
/// it), naming the command as `ctl`. `daemon_up`: a daemon serves this
/// state dir; without one every run waits as pending, so starting it comes
/// first.
pub(crate) fn next_steps(name: &str, dest: &str, ctl: &str, daemon_up: bool) -> String {
    let mut steps = Vec::new();
    if !daemon_up {
        steps.push((
            format!("{ctl} daemon install"),
            "start the daemon (macOS): it is not running, so runs wait as pending".to_owned(),
        ));
    }
    steps.push((
        format!("{ctl} apply"),
        "load it now (the daemon also picks it up on its next tick)".to_owned(),
    ));
    let footer = if name == "recap" {
        steps.push((
            format!("{ctl} -j recap"),
            "recap your open PRs and those merged in the last week".to_owned(),
        ));
        steps.push((
            format!("{ctl} -j recap -p pr=<url>"),
            "recap one PR (a URL or owner/repo#n)".to_owned(),
        ));
        format!(
            "Recaps land in the recap store (`beagle recap path`). Read them with\n\
             `beagle recap`, or on the iPhone app through `beagle serve`.\n\
             Make it yours: fill in the \"Your context\" section of\n  \
             {dest}/prompts/recap-write/00-recap.md\n\
             (your docs, code, ticket links), and list folders outside your home\n\
             under add_dirs in {dest}/recap-write.yaml.\n"
        )
    } else if name == "pr-review" {
        steps.push((
            format!("{ctl} -j pr-review/pr-review -p pr=<url>"),
            "review one PR (a URL or owner/repo#n); approves it on GitHub when safe".to_owned(),
        ));
        steps.push((
            format!("{ctl} -j pr-review/pr-review -p pr=<url>,dry_run=true"),
            "the same, but only record the approval it would post (would-post.json)".to_owned(),
        ));
        steps.push((
            format!("{ctl} -j pr-review/pr-review"),
            "review whatever is queued in `beagle tandem`".to_owned(),
        ));
        format!(
            "Each review lands in `beagle tandem` and on the phone (LGTM filed as done).\n\
             When it is safe to merge, pr-approve approves it on GitHub, pinned to the\n\
             reviewed commit; everything else waits for you in Tandem.\n\
             Review guides: your own *.md in ~/.config/beagle/pr-review/guides (or\n\
             $PR_REVIEW_GUIDES); install never touches that dir. Sample:\n  \
             {dest}/guides/terraform.sample.md\n\
             To review right after `beagle tandem add`, set in ~/.config/beagle/tandem.toml:\n  \
             kick = [\"beagle\", \"agent\", \"run\", \"pr-review/pr-review\"]\n"
        )
    } else if name == "sandboxed" {
        steps.push((
            format!("{ctl} -j issue-fix -p repo=<owner/name>,issue=<n>"),
            "fix one issue in a draft PR, inside `beagle sandbox`".to_owned(),
        ));
        "Set up `beagle sandbox` first (sandbox/README.md); its GitHub login must be\n\
         able to push to the repo. acme/widgets is a placeholder default.\n"
            .to_owned()
    } else {
        steps.push((
            format!("{ctl} -j <job>"),
            format!("run one now: {}", jobs(name).join(", ")),
        ));
        format!("Scheduled jobs run while the daemon is up (`{ctl} daemon install`).\n")
    };
    let width = steps.iter().map(|(cmd, _)| cmd.len()).max().unwrap_or(0);
    let mut out = format!("installed the {name} example into {dest}\n\nnext:\n");
    for (cmd, why) in &steps {
        let _ = writeln!(out, "  {cmd:<width$}  {why}");
    }
    out.push('\n');
    if daemon_up {
        out.push_str("The daemon is running: runs start on its next tick.\n\n");
    } else {
        let _ = writeln!(
            out,
            "No launchd, or just trying it? `{ctl} daemon run` runs the daemon in this terminal.\n"
        );
    }
    out.push_str(&footer);
    out
}
