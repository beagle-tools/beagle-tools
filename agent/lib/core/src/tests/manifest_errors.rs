//! Every way a manifest or project directory is refused, and the fields
//! that resolve relative to the manifest. Each refusal is an issue naming
//! the file; the rest of the fleet still loads.

use std::collections::BTreeMap;
use std::path::Path;

use super::*;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The issues of `out`, keyed by the offending file's name.
fn issues(out: &LoadOutcome) -> BTreeMap<String, String> {
    out.issues
        .iter()
        .map(|i| {
            let name = i.path.file_name().unwrap().to_string_lossy().into_owned();
            (name, i.message.clone())
        })
        .collect()
}

const SCRIPT: &str = "kind: Agent\nname: NAME\nrunner: script\nworkdir: /tmp\ncommand: x\n";
const PLAN: &str = "plan:\n  repo: acme/widgets\n  goal: g\n  done_when: [x]\n  prs: ['01-a: b']\n";
const CLAUDE: &str = "kind: Agent\nname: NAME\nrunner: claude\nworkdir: /tmp\nprompt: p.md\n";

#[test]
fn every_refused_agent_manifest_says_why() {
    let root = tempfile::tempdir().unwrap();
    let bad = root.path().join("bad");
    write(&bad.join("p.md"), "hi\n");
    std::fs::create_dir_all(bad.join("dir.yaml")).unwrap();
    let cases = [
        (
            "kind",
            SCRIPT.replace("kind: Agent", "kind: Thing"),
            "kind must be Agent, got Thing",
        ),
        ("slug", SCRIPT.replace("NAME", "Bad_Name"), "must be a slug"),
        (
            "tz",
            format!("{SCRIPT}timezone: local\n"),
            "timezone needs a schedule",
        ),
        (
            "rel",
            SCRIPT.replace("/tmp", "rel/dir"),
            "workdir must be an absolute path",
        ),
        (
            "plan",
            format!("{SCRIPT}{PLAN}"),
            "plan: is only for runner: sandbox",
        ),
        (
            "asp",
            format!("{CLAUDE}append_system_prompt: no.md\n"),
            "append_system_prompt file not found",
        ),
        (
            "envf",
            format!("{SCRIPT}env_file: no.env\n"),
            "env_file not found",
        ),
        (
            "maxc",
            format!("{SCRIPT}max_concurrent: 0\n"),
            "max_concurrent must be at least 1",
        ),
        (
            "tmo",
            format!("{SCRIPT}timeout_minutes: 0\n"),
            "timeout_minutes must be at least 1",
        ),
        (
            "nocmd",
            SCRIPT.replace("command: x\n", ""),
            "script runner requires command",
        ),
        (
            "cmdp",
            format!("{SCRIPT}prompt: p.md\n"),
            "script runner takes command, not prompt",
        ),
        (
            "llmcmd",
            format!("{CLAUDE}command: x\n"),
            "command is only for the script runner",
        ),
        (
            "noprompt",
            CLAUDE.replace("p.md", "no.md"),
            "prompt file not found",
        ),
    ];
    for (name, text, _) in &cases {
        write(
            &bad.join(format!("{name}.yaml")),
            &text.replace("NAME", name),
        );
    }

    let out = load_root(root.path()).unwrap();
    assert_eq!(out.agents.len(), 0);
    let issues = issues(&out);
    for (name, _, want) in &cases {
        let got = &issues[&format!("{name}.yaml")];
        assert!(got.contains(want), "{name}: {got}");
    }
    assert!(issues["dir.yaml"].starts_with("io error at"));
}

#[test]
fn every_refused_project_says_why() {
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    write(&r.join("kind/project.yaml"), "kind: Agent\n");
    write(&r.join("name/project.yaml"), "kind: Project\nname: other\n");
    write(&r.join("yaml/project.yaml"), "kind: [Project\n");
    write(
        &r.join("feat/project.yaml"),
        "kind: Project\nfeature: Not A Tool\n",
    );
    std::fs::create_dir_all(r.join("io/project.yaml")).unwrap();
    std::fs::create_dir_all(r.join("Bad Project")).unwrap();

    let out = load_root(r).unwrap();
    let by_dir = |dir: &str| {
        let issue = out
            .issues
            .iter()
            .find(|i| i.path.starts_with(r.join(dir)))
            .unwrap();
        issue.message.clone()
    };
    assert!(by_dir("kind").contains("kind must be Project, got Agent"));
    assert!(by_dir("name").contains(r#"must match its directory name "name""#));
    assert!(by_dir("yaml").starts_with("manifest error in"));
    assert!(by_dir("feat").contains("feature: "));
    assert!(by_dir("io").starts_with("io error at"));
    assert!(by_dir("Bad Project").contains("must be a slug"));
}

#[test]
fn an_unreadable_root_is_an_error_and_an_unreadable_project_an_issue() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    assert!(matches!(
        load_root(&root.path().join("missing")),
        Err(CoreError::Io { .. })
    ));
    let locked = root.path().join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = load_root(root.path()).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.issues.len(), 1);
    assert_eq!(out.issues[0].path, locked);
}

#[test]
fn optional_paths_resolve_against_the_manifest_and_sandbox_jobs_need_no_prompt() {
    let root = tempfile::tempdir().unwrap();
    let good = root.path().join("good");
    write(&good.join("e.env"), "A=1\n");
    write(
        &good.join("icons.yaml"),
        &format!(
            "{}env_file: e.env\nnotify_icon: icon.png\nnotify_icon_failure: /abs/fail.png\nadd_dirs: [/tmp/a]\n",
            SCRIPT.replace("NAME", "icons")
        ),
    );
    write(
        &good.join("boxed.yaml"),
        &format!("kind: Agent\nname: boxed\nrunner: sandbox\nworkdir: /tmp\n{PLAN}"),
    );
    for name in ["icons", "boxed"] {
        write(&crate::purpose::purpose_path(&good, name), "# purpose\n");
    }

    let out = load_root(root.path()).unwrap();
    assert_eq!(out.issues, []);
    let icons = out.agents.iter().find(|a| a.name == "icons").unwrap();
    assert_eq!(
        icons.env_file.as_deref(),
        Some(good.join("e.env").as_path())
    );
    assert_eq!(
        icons.notify_icon.as_deref(),
        Some(good.join("icon.png").as_path())
    );
    assert_eq!(
        icons.notify_icon_failure.as_deref(),
        Some(Path::new("/abs/fail.png"))
    );
    assert_eq!(icons.add_dirs, [Path::new("/tmp/a")]);
    let boxed = out.agents.iter().find(|a| a.name == "boxed").unwrap();
    assert_eq!(boxed.prompt, None);
    assert_eq!(boxed.runner, Runner::Sandbox);
}
