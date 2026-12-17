//! `beagle crew project add|set|unset|show`: changes keep the rest of
//! crew.toml byte for byte, every refusal leaves the file as it was, and
//! only the user and the manager may run it.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::Fixture;
use crate::audit;
use crate::config::load;
use crate::lead::Actor;
use crate::project_cli::{change, show, Change, Target};
use crate::state::StateDir;

/// A fixture whose crew.toml has comments, a trailing comment on alpha's
/// brains and a `[defaults]` table after the projects.
struct T {
    f: Fixture,
    state: tempfile::TempDir,
    path: PathBuf,
}

impl T {
    fn new() -> Self {
        let f = Fixture::new();
        let text = format!(
            "# My crew.\n{}\n# Projects not listed write nowhere.\n[defaults]\nbrains = []   # none\n",
            f.toml()
                .replace("[runners.claude]", "# the runner\n[runners.claude]")
                .replace("brains = [\"personal\"]", "brains = [\"personal\"]  # alpha's notes")
        );
        let path = f.write(&text);
        assert!(load(&path).is_ok(), "{:?}", load(&path));
        Self {
            f,
            state: tempfile::tempdir().unwrap(),
            path,
        }
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap()
    }

    fn state(&self) -> StateDir {
        StateDir::new(self.state.path())
    }

    fn run(&self, actor: Actor, c: &Change) -> Result<String, Vec<String>> {
        let state = self.state();
        change(
            &Target {
                path: &self.path,
                state: &state,
                actor,
                now: 1_000,
            },
            c,
        )
    }

    fn ok(&self, c: &Change) -> String {
        self.run(Actor::Manager, c).unwrap()
    }

    /// Refused, with the file byte-identical and no temp file left.
    fn refused(&self, c: &Change) -> Vec<String> {
        let before = self.text();
        let problems = self.run(Actor::Manager, c).unwrap_err();
        assert_eq!(self.text(), before, "{c:?}");
        let names: Vec<_> = std::fs::read_dir(self.f.dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.contains(".tmp")), "{names:?}");
        problems
    }
}

fn add(slug: &str, repo: Option<&str>, dir: Option<&Path>, brains: &[&str]) -> Change {
    Change::Add {
        slug: slug.into(),
        repo: repo.map(Into::into),
        dir: dir.map(|d| d.display().to_string()),
        brains: brains.iter().map(|b| (*b).to_owned()).collect(),
    }
}

fn set(slug: &str, key: &str, value: &str) -> Change {
    Change::Set {
        slug: slug.into(),
        key: key.into(),
        value: value.into(),
    }
}

fn unset(slug: &str, key: &str) -> Change {
    Change::Unset {
        slug: slug.into(),
        key: key.into(),
    }
}

#[test]
fn add_appends_one_table_and_keeps_every_other_byte() {
    let t = T::new();
    let before = t.text();
    let line = t.ok(&add("beta", Some("acme/widgets"), None, &["personal"]));
    assert!(line.contains("added [projects.beta]"), "{line}");
    let after = t.text();
    let block = "\n[projects.beta]\nrepo = \"acme/widgets\"\nbrains = [\"personal\"]\n";
    assert_eq!(after.replacen(block, "", 1), before, "{after}");
    // Right after the last project, before [defaults] and its comment.
    assert!(after.find("[projects.beta]") < after.find("# Projects not listed"));
    let c = load(&t.path).unwrap();
    assert_eq!(c.clone_repo("beta"), Some("acme/widgets"));
    assert_eq!(c.writable_brains("beta").len(), 1);
}

#[test]
fn add_into_a_file_with_no_projects_makes_the_table() {
    let t = T::new();
    let start = t.text().find("[projects.alpha]").unwrap();
    let end = t.text().find("\n# Projects not listed").unwrap();
    let mut text = t.text();
    text.replace_range(start..end, "");
    std::fs::write(&t.path, &text).unwrap();
    t.ok(&add("beta", Some("acme/widgets"), None, &[]));
    assert!(t.text().starts_with(&text[..start]), "{}", t.text());
    assert_eq!(load(&t.path).unwrap().projects.len(), 1);
}

#[test]
fn add_refuses_an_existing_slug_and_one_with_neither_repo_nor_dir() {
    let t = T::new();
    let p = t.refused(&add("alpha", Some("acme/widgets"), None, &[]));
    assert!(p[0].contains("already in crew.toml"), "{p:?}");
    let p = t.refused(&add("beta", None, None, &[]));
    assert!(p[0].contains("needs --repo"), "{p:?}");
    let p = t.refused(&add("Bad_Slug", Some("acme/widgets"), None, &[]));
    assert!(p[0].contains("not a project slug"), "{p:?}");
    let p = t.refused(&add("beta", Some("not a repo"), None, &[]));
    assert!(p[0].contains("repo: `not a repo`"), "{p:?}");
    let p = t.refused(&add("beta", None, Some(Path::new("relative/dir")), &[]));
    assert!(p[0].contains("absolute path"), "{p:?}");
}

#[test]
fn only_repo_dir_and_brains_may_change() {
    let t = T::new();
    let p = t.refused(&set("alpha", "merge_on_green", "true"));
    assert!(p[0].contains("merge rights are the user's"), "{p:?}");
    assert!(p[0].contains("repo, dir, brains"), "{p:?}");
    for key in ["model", "allow", "max_leads"] {
        let p = t.refused(&set("alpha", key, "x"));
        assert!(p[0].contains("the user's to edit"), "{key}: {p:?}");
    }
    let p = t.refused(&unset("alpha", "merge_on_green"));
    assert!(p[0].contains("merge rights"), "{p:?}");
}

#[test]
fn brains_must_name_a_brain_crew_toml_defines() {
    let t = T::new();
    let p = t.refused(&set("alpha", "brains", "personal,work"));
    assert!(p[0].contains("`work` is not a [[brains]] name"), "{p:?}");
    assert!(p[0].contains("known: personal"), "{p:?}");
    t.refused(&add("beta", Some("acme/widgets"), None, &["nope"]));
}

#[test]
fn a_change_that_breaks_the_config_leaves_the_file_as_it_was() {
    let t = T::new();
    // The loader's checks: a dir that isn't a folder, a project with
    // neither repo nor dir, a project that isn't there.
    let p = t.refused(&set("alpha", "dir", "/nonexistent/crew-project-x"));
    assert!(p.iter().any(|p| p.contains("is not a folder")), "{p:?}");
    let p = t.refused(&unset("alpha", "dir"));
    assert!(p.iter().any(|p| p.contains("needs repo")), "{p:?}");
    let p = t.refused(&set("ghost", "repo", "acme/widgets"));
    assert!(p[0].contains("no [projects.ghost]"), "{p:?}");
    // A crew.toml already invalid elsewhere: no change lands.
    let broken = t.text() + "\n[limits]\nmax_leads = 0\n";
    std::fs::write(&t.path, &broken).unwrap();
    let p = t.refused(&add("beta", Some("acme/widgets"), None, &[]));
    assert!(p.iter().any(|p| p.contains("max_leads")), "{p:?}");
}

#[test]
fn set_and_unset_change_one_key_in_place() {
    let t = T::new();
    t.ok(&add("beta", Some("acme/widgets"), None, &[]));
    t.ok(&set("beta", "repo", "acme/gadgets"));
    t.ok(&set("beta", "brains", "personal"));
    let c = load(&t.path).unwrap();
    assert_eq!(c.clone_repo("beta"), Some("acme/gadgets"));
    assert_eq!(c.projects["beta"].brains, ["personal"]);
    t.ok(&unset("beta", "brains"));
    assert!(!t
        .text()
        .contains("[projects.beta]\nrepo = \"acme/gadgets\"\nbrains"));
    // Clearing alpha's brains keeps the comment on that line.
    t.ok(&set("alpha", "brains", ""));
    assert!(
        t.text().contains("brains = []  # alpha's notes\n"),
        "{}",
        t.text()
    );
    let other = t.f.path("alpha2");
    std::fs::create_dir_all(&other).unwrap();
    t.ok(&set("alpha", "dir", &other.display().to_string()));
    assert_eq!(load(&t.path).unwrap().project_dir("alpha"), Some(other));
    assert!(t.text().starts_with("# My crew.\n"));
    assert!(t.text().ends_with("[defaults]\nbrains = []   # none\n"));
}

#[test]
fn the_file_keeps_its_mode_and_a_symlink_stays_a_symlink() {
    let t = T::new();
    std::fs::set_permissions(&t.path, std::fs::Permissions::from_mode(0o640)).unwrap();
    t.ok(&add("beta", Some("acme/widgets"), None, &[]));
    let mode = std::fs::metadata(&t.path).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o640);
    // crew.toml linked from a dotfiles folder: the link is kept.
    let link = t.f.path("linked.toml");
    std::os::unix::fs::symlink(&t.path, &link).unwrap();
    let state = t.state();
    let target = Target {
        path: &link,
        state: &state,
        actor: Actor::User,
        now: 1,
    };
    change(&target, &set("beta", "repo", "acme/gadgets")).unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(t.text().contains("repo = \"acme/gadgets\""));
}

#[test]
fn show_prints_the_projects() {
    let t = T::new();
    t.ok(&add("beta", Some("acme/widgets"), None, &[]));
    let state = t.state();
    let target = Target {
        path: &t.path,
        state: &state,
        actor: Actor::Manager,
        now: 1,
    };
    let all = show(&target, None).unwrap();
    assert!(
        all.contains("[projects.alpha]") && all.contains("[projects.beta]"),
        "{all}"
    );
    let one = show(&target, Some("beta")).unwrap();
    assert!(
        one.contains("repo = \"acme/widgets\"") && !one.contains("alpha"),
        "{one}"
    );
    assert!(show(&target, Some("ghost")).is_err());
}

#[test]
fn a_lead_the_watcher_and_a_sweep_are_refused_and_the_manager_is_audited() {
    let t = T::new();
    let before = t.text();
    for actor in [Actor::Lead, Actor::Watcher, Actor::Sweep] {
        let p = t.run(actor, &set("alpha", "brains", "")).unwrap_err();
        assert!(
            p[0].contains("may not run `beagle crew project set`"),
            "{p:?}"
        );
        let state = t.state();
        let target = Target {
            path: &t.path,
            state: &state,
            actor,
            now: 1,
        };
        assert!(show(&target, None).is_err());
    }
    assert_eq!(t.text(), before);
    let lines = audit::read(&t.state());
    let refused = lines.iter().filter(|l| l.action == "limit.refused").count();
    assert_eq!(refused, 6, "{lines:#?}");
    assert!(!lines.iter().any(|l| l.action == "config.project"));

    t.ok(&set("alpha", "brains", ""));
    t.refused(&set("alpha", "merge_on_green", "true"));
    let lines = audit::read(&t.state());
    let changes: Vec<_> = lines
        .iter()
        .filter(|l| l.action == "config.project")
        .collect();
    assert_eq!(changes.len(), 2, "{lines:#?}");
    let ok = changes[0];
    assert_eq!(
        (ok.result.as_str(), ok.actor.kind.as_str()),
        ("ok", "manager")
    );
    assert_eq!(ok.project, "alpha");
    assert_eq!(
        ok.config.as_deref(),
        Some(t.path.display().to_string().as_str())
    );
    assert_eq!(
        ok.detail,
        serde_json::json!({ "slug": "alpha", "action": "set", "key": "brains", "value": "" })
    );
    assert_eq!(changes[1].result, "refused");
    assert_eq!(changes[1].detail["problems"], 1);
}
