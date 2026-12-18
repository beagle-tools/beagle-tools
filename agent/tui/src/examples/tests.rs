// Tests should fail loudly on a broken fixture; unwrapping is the clearest way.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use super::*;

fn on_disk() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples")
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, root, out);
        } else {
            let rel = path.strip_prefix(root).unwrap();
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// A temp manifests root plus a home and data dir around it.
struct Rig {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    manifests: PathBuf,
    data: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        Self {
            manifests: home.join(".config/agentd/manifests"),
            data: home.join(".local/state/agentd/data"),
            home,
            _tmp: tmp,
        }
    }

    fn target(&self) -> Target<'_> {
        Target {
            manifests: &self.manifests,
            home: &self.home,
            data_dir: &self.data,
            recap_store: None,
        }
    }
}

#[test]
fn embeds_every_file() {
    let mut disk = Vec::new();
    walk(&on_disk(), &on_disk(), &mut disk);
    disk.sort();
    let embedded: Vec<String> = FILES.iter().map(|(p, _)| (*p).to_owned()).collect();
    assert_eq!(
        embedded, disk,
        "files.rs must list every file under agent/examples"
    );
}

#[test]
fn lists_five_examples_with_descriptions() {
    assert_eq!(
        names(),
        ["baseline", "demo", "pr-review", "recap", "sandboxed"]
    );
    for name in names() {
        assert!(!description(name).is_empty(), "{name} has no description");
    }
    assert!(description("recap").starts_with("PR recaps"));
    assert!(description("pr-review").starts_with("PR review"));
}

#[test]
fn installs_files_byte_for_byte_at_the_default_paths() {
    let rig = Rig::new();
    let dest = install_into("recap", false, &rig.target()).unwrap();
    assert_eq!(dest, rig.manifests.join("recap"));
    let mut got = Vec::new();
    walk(&dest, &dest, &mut got);
    got.sort();
    let want: Vec<&str> = files_of("recap").map(|(rel, _)| rel).collect();
    assert_eq!(got, want);
    for (rel, body) in files_of("recap") {
        assert_eq!(
            std::fs::read_to_string(dest.join(rel)).unwrap(),
            body,
            "{rel}"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dest.join("scripts/recap-gate.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

#[test]
fn refuses_an_existing_folder_without_force() {
    let rig = Rig::new();
    install_into("demo", false, &rig.target()).unwrap();
    let err = install_into("demo", false, &rig.target()).unwrap_err();
    assert!(err.to_string().contains("--force"), "{err}");
}

#[test]
fn force_overwrites_the_examples_files_and_keeps_others() {
    let rig = Rig::new();
    let dest = install_into("recap", false, &rig.target()).unwrap();
    let prompt = dest.join("prompts/recap-write/00-recap.md");
    std::fs::write(&prompt, "edited").unwrap();
    std::fs::write(dest.join("mine.txt"), "keep").unwrap();
    install_into("recap", true, &rig.target()).unwrap();
    assert_ne!(std::fs::read_to_string(&prompt).unwrap(), "edited");
    assert_eq!(
        std::fs::read_to_string(dest.join("mine.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn rejects_an_unknown_name() {
    let rig = Rig::new();
    let err = install_into("nope", false, &rig.target()).unwrap_err();
    assert!(
        err.to_string()
            .contains("baseline, demo, pr-review, recap, sandboxed"),
        "{err}"
    );
    assert!(!rig.manifests.join("nope").exists());
}

#[test]
fn every_installed_example_loads_cleanly() {
    let rig = Rig::new();
    for name in names() {
        install_into(name, false, &rig.target()).unwrap();
    }
    let outcome = agent_core::manifest::load_root(&rig.manifests).unwrap();
    assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    assert_eq!(outcome.projects.len(), 5);
    for job in ["recap/recap", "pr-review/pr-review", "sandboxed/issue-fix"] {
        assert!(
            outcome.agents.iter().any(|a| a.qualified_name() == job),
            "{job} did not load"
        );
    }
}

#[test]
fn moved_dirs_are_rewritten() {
    let rig = Rig::new();
    let store = rig.home.join("notes/recaps");
    let elsewhere = Path::new("/srv/agentd/manifests");
    let data = Path::new("/var/agentd/data");
    let target = Target {
        manifests: elsewhere,
        home: &rig.home,
        data_dir: data,
        recap_store: Some(&store),
    };
    let gate = files_of("recap")
        .find(|(r, _)| *r == "recap.yaml")
        .unwrap()
        .1;
    assert!(render("recap", "recap.yaml", gate, &target)
        .contains("command: sh /srv/agentd/manifests/recap/scripts/recap-gate.sh"));
    let writer = files_of("recap")
        .find(|(r, _)| *r == "recap-write.yaml")
        .unwrap()
        .1;
    let out = render("recap", "recap-write.yaml", writer, &target);
    assert!(out.contains("- Edit(~/notes/recaps/**)"), "{out}");
    assert!(out.contains("- Edit(//var/agentd/data/**)"), "{out}");
    assert!(!out.contains("Edit(~/recaps/**)"));
    let reviewer = files_of("pr-review")
        .find(|(r, _)| *r == "pr-reviewer.yaml")
        .unwrap()
        .1;
    let out = render("pr-review", "pr-reviewer.yaml", reviewer, &target);
    assert!(out.contains("- Edit(//var/agentd/data/**)"), "{out}");
    assert!(
        !out.contains("Edit(~/.local/state/agentd/data/**)"),
        "{out}"
    );
    // Markdown is never touched.
    let md = "see ~/.config/agentd/manifests/recap/";
    assert_eq!(
        render("recap", "jobs/recap/job-purpose.md", md, &target),
        md
    );
}

#[test]
fn rules_and_paths_match_the_gates_forms() {
    let home = Path::new("/home/u");
    assert_eq!(
        edit_rule(Path::new("/home/u/recaps"), home),
        "Edit(~/recaps/**)"
    );
    assert_eq!(
        edit_rule(Path::new("/data/recaps"), home),
        "Edit(//data/recaps/**)"
    );
    assert_eq!(shell_path(Path::new("/home/u/a/b"), home), "~/a/b");
    assert_eq!(shell_path(Path::new("/opt/a b"), home), "'/opt/a b'");
}

#[test]
fn next_steps_name_the_command_and_the_jobs() {
    let recap = next_steps("recap", "~/m/recap", "beagle agent", true);
    for want in [
        "beagle agent apply",
        "beagle agent -j recap",
        "-p pr=<url>",
        "beagle recap",
        "beagle serve",
        "\"Your context\"",
        "~/m/recap/prompts/recap-write/00-recap.md",
    ] {
        assert!(recap.contains(want), "missing {want:?} in:\n{recap}");
    }
    let review = next_steps("pr-review", "~/m/pr-review", "beagle agent", true);
    for want in [
        "beagle agent -j pr-review/pr-review -p pr=<url>",
        "dry_run=true",
        "~/.config/beagle/pr-review/guides",
        "~/m/pr-review/guides/terraform.sample.md",
        "LGTM",
        "kick = [\"beagle\", \"agent\", \"run\", \"pr-review/pr-review\"]",
    ] {
        assert!(review.contains(want), "missing {want:?} in:\n{review}");
    }
    let demo = next_steps("demo", "~/m/demo", "agentctl", true);
    assert!(demo.contains("agentctl -j <job>"), "{demo}");
    assert!(
        demo.contains("fanout, review-queue, writeup, writeup-stage"),
        "{demo}"
    );
}

#[test]
fn next_steps_say_how_to_start_a_stopped_daemon() {
    let down = next_steps("recap", "~/m/recap", "beagle agent", false);
    for want in [
        "beagle agent daemon install",
        "not running, so runs wait as pending",
        "`beagle agent daemon run`",
    ] {
        assert!(down.contains(want), "missing {want:?} in:\n{down}");
    }
    // Starting the daemon comes before anything that queues a run.
    let first = down.lines().find(|l| l.starts_with("  ")).unwrap();
    assert!(first.contains("daemon install"), "{down}");
    assert!(!down.contains("The daemon is running"), "{down}");

    let up = next_steps("recap", "~/m/recap", "beagle agent", true);
    assert!(up.contains("The daemon is running"), "{up}");
    assert!(!up.contains("daemon install"), "{up}");
    assert!(!up.contains("daemon run"), "{up}");
}

/// Installs recap with the store `store(home)`; the writer's text and the
/// loaded manifests.
fn installed_writer(
    store: impl Fn(&Path) -> PathBuf,
) -> (String, agent_core::manifest::LoadOutcome) {
    let rig = Rig::new();
    let store = store(&rig.home);
    let target = Target {
        recap_store: Some(&store),
        ..rig.target()
    };
    let dest = install_into("recap", false, &target).unwrap();
    let text = std::fs::read_to_string(dest.join("recap-write.yaml")).unwrap();
    let outcome = agent_core::manifest::load_root(&rig.manifests).unwrap();
    (text, outcome)
}

fn writer_add_dirs(outcome: &agent_core::manifest::LoadOutcome) -> Vec<PathBuf> {
    assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    outcome
        .agents
        .iter()
        .find(|a| a.qualified_name() == "recap/recap-write")
        .unwrap()
        .add_dirs
        .clone()
}

#[test]
fn a_store_outside_home_is_added_to_the_writers_add_dirs() {
    let store = Path::new("/data/team notes/recaps");
    let (text, outcome) = installed_writer(|_| store.to_path_buf());
    assert_eq!(writer_add_dirs(&outcome), vec![store.to_path_buf()]);
    // The commented examples stay, under the now-live key.
    assert!(
        text.contains("add_dirs:\n  - /data/team notes/recaps # the recap store"),
        "{text}"
    );
    assert!(text.contains("#   - /path/to/your/docs\n#   - /path/to/your/code"));
    assert!(!text.contains("# add_dirs:"), "{text}");
}

#[test]
fn a_store_under_home_leaves_add_dirs_commented() {
    let (text, outcome) = installed_writer(|home| home.join("notes/recaps"));
    assert_eq!(writer_add_dirs(&outcome), Vec::<PathBuf>::new());
    assert!(
        text.contains("# add_dirs:\n#   - /path/to/your/docs"),
        "{text}"
    );
}
