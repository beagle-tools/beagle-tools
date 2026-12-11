//! `beagle crew brain write` against throwaway git repos: a bare origin
//! and crew's own clone in a temp folder (never a real brain).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::lead::H;
use crate::audit::{query, Filter, Line};
use crate::brain::scan::{Hit, Scanner};
use crate::brain::{parse_request, BrainTiming, Caller, Change, Outcome};
use crate::lead::Actor;

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A bare origin seeded with a brain `notes/` (Home, a Tools hub).
pub(super) struct Origin {
    pub dir: tempfile::TempDir,
}

impl Origin {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let o = Self { dir };
        git(
            o.dir.path(),
            &["init", "-q", "--bare", "-b", "main", "origin.git"],
        );
        git(o.dir.path(), &["clone", "-q", "origin.git", "seed"]);
        let seed = o.dir.path().join("seed");
        std::fs::create_dir_all(seed.join("notes")).unwrap();
        std::fs::write(seed.join("notes/Home.md"), "# Home\n\n- [[Tools]]\n").unwrap();
        std::fs::write(
            seed.join("notes/Tools.md"),
            "---\ntitle: Tools\nupdated: 2026-01-01\n---\n# Tools\n\n- [[Home]] — start\n",
        )
        .unwrap();
        std::fs::write(seed.join("README.md"), "not a brain file\n").unwrap();
        git(&seed, &["add", "-A"]);
        git(&seed, &["commit", "-q", "-m", "seed"]);
        git(&seed, &["push", "-q", "origin", "HEAD:main"]);
        o
    }

    pub fn url(&self) -> String {
        self.dir.path().join("origin.git").display().to_string()
    }

    /// A file on `main`, if it exists.
    pub fn show(&self, path: &str) -> Option<String> {
        let out = Command::new("git")
            .current_dir(self.dir.path().join("origin.git"))
            .args(["show", &format!("main:{path}")])
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn commits(&self) -> usize {
        git(
            &self.dir.path().join("origin.git"),
            &["rev-list", "--count", "main"],
        )
        .trim()
        .parse()
        .unwrap()
    }

    pub fn last_message(&self) -> String {
        git(
            &self.dir.path().join("origin.git"),
            &["log", "-1", "--format=%B", "main"],
        )
    }

    /// The harness with `alpha` allowed to write `notes` in this origin.
    pub fn harness(&self) -> H {
        let h = H::new("");
        let toml = h.fx.toml().replace(
            "remote = \"git@example.com:me/brains.git\"\nsubdir = \"personal\"",
            &format!("remote = \"{}\"\nsubdir = \"notes\"", self.url()),
        );
        let toml = toml.replace("name = \"personal\"", "name = \"notes\"");
        let toml = toml.replace("brains = [\"personal\"]", "brains = [\"notes\"]");
        h.with_toml(&toml)
    }
}

/// Flags staged text holding `SECRET-`, like gitleaks would.
#[derive(Debug, Clone)]
pub(super) struct FakeScan;

impl Scanner for FakeScan {
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn scan(&self, repo: &Path, _: &[String], _: &Path) -> Result<Vec<Hit>, String> {
        let diff = git(repo, &["diff", "--cached"]);
        Ok(if diff.contains("SECRET-") {
            vec![Hit {
                rule: "fake-secret".to_owned(),
                file: "x".to_owned(),
            }]
        } else {
            Vec::new()
        })
    }
}

pub(super) fn quick() -> BrainTiming {
    BrainTiming {
        attempts: 5,
        base: Duration::from_millis(10),
        cap: Duration::from_millis(80),
        lock_wait: Duration::from_secs(60),
    }
}

pub(super) fn caller() -> Caller {
    Caller {
        project: "alpha".to_owned(),
        session: Some("s-1".to_owned()),
        task: Some("03-add-retry".to_owned()),
    }
}

pub(super) fn note(name: &str, body: &str) -> Vec<Change> {
    vec![Change {
        path: format!("{name}.md"),
        kind: crate::brain::Kind::Add,
        content: Some(format!(
            "---\ntitle: {name}\nupdated: 2026-01-01\n---\n{body}\n"
        )),
        patch: None,
        base_sha256: None,
        hubs: vec![crate::brain::HubLink {
            hub: "Tools.md".to_owned(),
            summary: format!("about {name}"),
        }],
    }]
}

pub(super) fn write(h: &H, actor: Actor, changes: &[Change]) -> Result<Outcome, String> {
    h.run(actor, |c| {
        c.brain_write("notes", changes, &caller(), &FakeScan, quick())
    })
}

pub(super) fn audit(h: &H, action: &str) -> Vec<Line> {
    query(&h.state(), &Filter::default())
        .into_iter()
        .filter(|l| l.action == action)
        .collect()
}

pub(super) fn clone_dir(h: &H) -> PathBuf {
    let dir = h.state().root().join("brain/clone");
    std::fs::read_dir(dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
}

#[test]
fn a_new_note_lands_with_its_hub_link_and_trailers() {
    let o = Origin::new();
    let h = o.harness();
    let out = write(&h, Actor::Lead, &note("Retry budget", "Three tries.")).unwrap();
    assert!(
        matches!(out, Outcome::Pushed { attempts: 1, .. }),
        "{out:?}"
    );
    let text = o.show("notes/Retry budget.md").unwrap();
    assert!(text.contains("Three tries."));
    let hub = o.show("notes/Tools.md").unwrap();
    assert!(
        hub.ends_with("- [[Retry budget]] — about Retry budget\n"),
        "{hub}"
    );
    assert_eq!(hub.matches("updated:").count(), 1);
    assert!(!hub.contains("updated: 2026-01-01"), "bumped: {hub}");
    let msg = o.last_message();
    assert!(msg.starts_with("notes: add Retry budget\n"), "{msg}");
    assert!(
        msg.contains("crew-lead: alpha/03\n") && msg.contains("crew-session: s-1\n"),
        "{msg}"
    );
    let lines = audit(&h, "brain.write");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].project, "alpha");
    let detail = lines[0].detail.to_string();
    assert!(
        !detail.contains("Three tries") && !detail.contains("Retry budget"),
        "{detail}"
    );
    // The same write again: nothing to do, no new commit.
    let before = o.commits();
    let again = write(&h, Actor::Lead, &note("Retry budget", "Three tries.")).unwrap();
    assert_eq!(again, Outcome::AlreadyUpstream);
    assert_eq!(o.commits(), before);
    // Only the brain's files were committed.
    let files = git(
        &o.dir.path().join("origin.git"),
        &["show", "--name-only", "--format=", "main"],
    );
    assert!(files.lines().all(|f| f.starts_with("notes/")), "{files}");
}

#[test]
fn an_update_patches_a_section_on_top_of_newer_upstream_work() {
    let o = Origin::new();
    let h = o.harness();
    write(&h, Actor::Lead, &note("Cache", "## Details\n\nold")).unwrap();
    // Someone else pushes to the same note meanwhile.
    let seed = o.dir.path().join("seed");
    git(&seed, &["pull", "-q", "origin", "main"]);
    let path = seed.join("notes/Cache.md");
    let text = std::fs::read_to_string(&path).unwrap() + "\n## Related\n\n- [[Home]]\n";
    std::fs::write(&path, text).unwrap();
    git(&seed, &["commit", "-qam", "user edit"]);
    git(&seed, &["push", "-q", "origin", "HEAD:main"]);
    let section = parse_request(
        r###"[{"path":"Cache.md","kind":"update","patch":{"heading":"## Details","text":"new"}}]"###,
    )
    .unwrap();
    assert!(matches!(
        write(&h, Actor::Lead, &section).unwrap(),
        Outcome::Pushed { .. }
    ));
    let after = o.show("notes/Cache.md").unwrap();
    assert!(
        after.contains("## Details\n\nnew\n") && after.contains("## Related"),
        "{after}"
    );
    assert!(o.last_message().starts_with("notes: update Cache"));
}

#[test]
fn hub_links_are_never_duplicated() {
    let o = Origin::new();
    let h = o.harness();
    // A second write with another summary leaves the hub alone.
    let mut changes = note("Other", "x");
    changes[0].hubs[0].summary = "first".to_owned();
    write(&h, Actor::Lead, &changes).unwrap();
    changes[0].hubs[0].summary = "a different summary".to_owned();
    assert_eq!(
        write(&h, Actor::Lead, &changes).unwrap(),
        Outcome::AlreadyUpstream
    );
    let hub = o.show("notes/Tools.md").unwrap();
    assert_eq!(hub.matches("[[Other]]").count(), 1, "{hub}");
}

#[test]
fn an_add_over_a_different_note_is_a_conflict_and_writes_nothing() {
    let o = Origin::new();
    let h = o.harness();
    write(&h, Actor::Lead, &note("Cache", "mine")).unwrap();
    let before = o.commits();
    let e = write(&h, Actor::Lead, &note("Cache", "theirs")).unwrap_err();
    assert!(
        e.starts_with("brain_conflict:") && e.contains("send an `update`"),
        "{e}"
    );
    assert_eq!(o.commits(), before);
    let refused = audit(&h, "brain.refused");
    assert_eq!(refused[0].detail["reason"], "conflict");
}

#[test]
fn a_secret_is_refused_and_nothing_is_kept() {
    let o = Origin::new();
    let h = o.harness();
    let before = o.commits();
    let e = write(&h, Actor::Lead, &note("Keys", "token SECRET-abc123")).unwrap_err();
    assert!(e.starts_with("brain_refused: the secret scan"), "{e}");
    assert!(
        e.contains("fake-secret") && !e.contains("SECRET-abc123"),
        "{e}"
    );
    assert_eq!(o.commits(), before);
    let clone = clone_dir(&h);
    assert_eq!(git(&clone, &["status", "--porcelain"]).trim(), "");
    assert!(!clone.join("notes/Keys.md").exists());
    // The blob `git add` stored was pruned.
    let loose = git(&clone, &["fsck", "--unreachable", "--no-reflogs"]);
    assert!(loose.trim().is_empty(), "{loose}");
    let line = &audit(&h, "brain.refused")[0];
    assert_eq!(line.detail["reason"], "secret");
    assert!(!line.detail.to_string().contains("SECRET"), "{line:?}");
    assert_eq!(crate::brain::outbox::list(&h.state()).0, vec![]);
}

#[test]
fn only_a_lead_writes_and_only_its_allowed_brains() {
    let o = Origin::new();
    let h = o.harness();
    for actor in [Actor::Manager, Actor::User, Actor::Watcher] {
        let e = write(&h, actor, &note("A", "x")).unwrap_err();
        assert!(e.contains("only a lead writes brains"), "{e}");
    }
    let beta = Caller {
        project: "beta".to_owned(),
        ..caller()
    };
    let e = h
        .run(Actor::Lead, |c| {
            c.brain_write("notes", &note("A", "x"), &beta, &FakeScan, quick())
        })
        .unwrap_err();
    assert!(e.contains("may not write the brain `notes`"), "{e}");
    let e = h
        .run(Actor::Lead, |c| {
            c.brain_write("other", &note("A", "x"), &caller(), &FakeScan, quick())
        })
        .unwrap_err();
    assert!(e.contains("may not write"), "{e}");
    let e = h
        .run(Actor::Lead, |c| {
            let none = crate::brain::scan::Gitleaks { bin: None };
            c.brain_write("notes", &note("A", "x"), &caller(), &none, quick())
        })
        .unwrap_err();
    assert!(
        e.contains("gitleaks is not installed") && e.contains("brew install gitleaks"),
        "{e}"
    );
    let reasons: Vec<String> = audit(&h, "brain.refused")
        .iter()
        .map(|l| l.detail["reason"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        reasons,
        [
            "role",
            "role",
            "role",
            "allowlist",
            "allowlist",
            "no_scanner"
        ]
    );
    assert_eq!(o.commits(), 1, "nothing written");
}

#[test]
fn a_symlink_in_the_brain_is_never_written_through() {
    let o = Origin::new();
    let seed = o.dir.path().join("seed");
    std::os::unix::fs::symlink("../elsewhere", seed.join("notes/link")).unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-qm", "link"]);
    git(&seed, &["push", "-q", "origin", "HEAD:main"]);
    let h = o.harness();
    let changes = parse_request(r#"[{"path":"link/Note.md","kind":"add","content":"x"}]"#).unwrap();
    let e = write(&h, Actor::Lead, &changes).unwrap_err();
    assert!(e.contains("symlink"), "{e}");
    assert!(!o.dir.path().join("elsewhere").exists());
}
