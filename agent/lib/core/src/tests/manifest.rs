use super::*;

/// Writes a file; an agent manifest also gets its job-purpose.md, so
/// these tests stay about what they test (see purpose.rs for that rule).
fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    if let (Some(name), true) = (path.file_stem(), text.starts_with("kind: Agent")) {
        let purpose = crate::purpose::purpose_path(path.parent().unwrap(), &name.to_string_lossy());
        std::fs::create_dir_all(purpose.parent().unwrap()).unwrap();
        std::fs::write(purpose, "# purpose\n").unwrap();
    }
}

fn temp_root(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("agent-core-manifest-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn script_runner_takes_command_not_prompt() {
    let root = temp_root("script");
    write(
        &root.join("demo/fanout.yaml"),
        "kind: Agent\nname: fanout\nrunner: script\nworkdir: /tmp\ncommand: ./check.sh\n",
    );
    write(
        &root.join("demo/bad-noprompt.yaml"),
        "kind: Agent\nname: bad-noprompt\nrunner: claude\nworkdir: /tmp\n",
    );
    write(
        &root.join("demo/bad-tools.yaml"),
        "kind: Agent\nname: bad-tools\nrunner: script\nworkdir: /tmp\ncommand: x\nallowed_tools: [Bash]\n",
    );

    let out = load_root(&root).unwrap();
    assert_eq!(out.agents.len(), 1);
    let script = &out.agents[0];
    assert_eq!(script.runner, Runner::Script);
    assert_eq!(script.command.as_deref(), Some("./check.sh"));
    assert!(script.prompt.is_none());
    assert_eq!(out.issues.len(), 2);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn directory_prompt_must_contain_md_files() {
    let root = temp_root("dirprompt");
    write(
        &root.join("personal/prompts/digest/00-persona.md"),
        "you are…",
    );
    std::fs::create_dir_all(root.join("personal/prompts/empty")).unwrap();
    write(
        &root.join("personal/digest.yaml"),
        "kind: Agent\nname: digest\nrunner: claude\nworkdir: /tmp\nprompt: prompts/digest\n",
    );
    write(
        &root.join("personal/broken.yaml"),
        "kind: Agent\nname: broken\nrunner: claude\nworkdir: /tmp\nprompt: prompts/empty\n",
    );

    let out = load_root(&root).unwrap();
    assert_eq!(out.agents.len(), 1);
    assert!(out.agents[0].prompt.as_ref().unwrap().is_dir());
    assert_eq!(out.issues.len(), 1);
    assert!(out.issues[0].message.contains("no .md files"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn loads_project_with_agent_and_reports_bad_files() {
    let root = temp_root("load");
    let prompt = root.join("personal/prompts/digest.md");
    write(&prompt, "Summarize my day.");
    write(
        &root.join("personal/project.yaml"),
        "kind: Project\ndescription: personal automations\n",
    );
    write(
        &root.join("personal/digest.yaml"),
        "kind: Agent\nname: digest\nrunner: claude\nschedule: \"0 7 * * *\"\nworkdir: /tmp\nprompt: prompts/digest.md\n",
    );
    write(
        &root.join("personal/broken.yaml"),
        "kind: Agent\nname: [not a string\n",
    );

    let out = load_root(&root).unwrap();
    assert_eq!(out.projects.len(), 1);
    assert_eq!(
        out.projects[0].description.as_deref(),
        Some("personal automations")
    );
    assert_eq!(out.agents.len(), 1);
    let agent = &out.agents[0];
    assert_eq!(agent.qualified_name(), "personal/digest");
    assert!(agent.prompt.as_ref().unwrap().is_absolute());
    assert_eq!(agent.timeout_minutes, 30);
    assert_eq!(out.issues.len(), 1);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn codex_sandbox_loads_and_defaults_to_off() {
    let root = temp_root("sandbox");
    write(
        &root.join("demo/boxed.yaml"),
        "kind: Agent\nname: boxed\nrunner: codex\nworkdir: /tmp\nprompt: p.md\nsandbox: workspace-write\n",
    );
    write(&root.join("demo/p.md"), "hi\n");
    write(
        &root.join("demo/open.yaml"),
        "kind: Agent\nname: open\nrunner: codex\nworkdir: /tmp\nprompt: p.md\n",
    );
    let out = load_root(&root).unwrap();
    let by_name = |n: &str| out.agents.iter().find(|a| a.name == n).unwrap().sandbox;
    assert_eq!(by_name("boxed"), crate::types::CodexSandbox::WorkspaceWrite);
    assert_eq!(by_name("open"), crate::types::CodexSandbox::Off);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn github_writes_are_off_unless_the_manifest_allows_them() {
    let root = temp_root("ghwrites");
    write(
        &root.join("demo/merger.yaml"),
        "kind: Agent\nname: merger\nrunner: claude\nworkdir: /tmp\nprompt: p.md\nallow_github_writes: true\n",
    );
    write(&root.join("demo/p.md"), "hi\n");
    write(
        &root.join("demo/reader.yaml"),
        "kind: Agent\nname: reader\nrunner: claude\nworkdir: /tmp\nprompt: p.md\n",
    );
    let out = load_root(&root).unwrap();
    let by_name = |n: &str| {
        out.agents
            .iter()
            .find(|a| a.name == n)
            .unwrap()
            .allow_github_writes
    };
    assert!(by_name("merger"));
    assert!(!by_name("reader"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn feature_comes_from_the_agent_else_its_project() {
    let root = temp_root("feature");
    write(
        &root.join("recap/project.yaml"),
        "kind: Project\nfeature: recap\n",
    );
    write(
        &root.join("recap/gate.yaml"),
        "kind: Agent\nname: gate\nrunner: script\nworkdir: /tmp\ncommand: x\n",
    );
    write(
        &root.join("recap/review.yaml"),
        "kind: Agent\nname: review\nrunner: script\nworkdir: /tmp\ncommand: x\nfeature: tandem\n",
    );
    write(
        &root.join("plain/job.yaml"),
        "kind: Agent\nname: job\nrunner: script\nworkdir: /tmp\ncommand: x\n",
    );
    write(
        &root.join("plain/bad.yaml"),
        "kind: Agent\nname: bad\nrunner: script\nworkdir: /tmp\ncommand: x\nfeature: Not A Tool\n",
    );

    let out = load_root(&root).unwrap();
    let feature = |name: &str| {
        let spec = out.agents.iter().find(|a| a.name == name).unwrap();
        spec.feature.clone()
    };
    assert_eq!(feature("gate").as_deref(), Some("recap"));
    assert_eq!(feature("review").as_deref(), Some("tandem"));
    assert_eq!(feature("job"), None);
    assert_eq!(out.issues.len(), 1, "{:?}", out.issues);
    assert!(out.issues[0].message.contains("feature"));

    let _ = std::fs::remove_dir_all(&root);
}
