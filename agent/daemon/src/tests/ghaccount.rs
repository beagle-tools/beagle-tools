//! Tests for the run's GitHub account: which repo a run is about, the
//! account the mapping gives it, and what the run gets — with a fake
//! `origin` and a fake `gh auth token`, never the real ones.

// Tests should fail loudly on a broken fixture; unwrapping is the clearest way.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use agent_core::params::ParamSpec;
use agent_core::types::{
    AgentSpec, CodexSandbox, ConcurrencyPolicy, Isolation, Run, Runner, ScheduleTz,
};
use beagle_utils::gh::mapping::{Error, Mapping};
use beagle_utils::gh::RepoRef;

use super::{decide, find_repo, Found, Signin, ACCOUNT_FILE};

const MAP: &str = r#"
default = "octocat"

[orgs]
acme = "acme-bot"

[repos]
"acme/widgets" = "octocat"
"#;

fn spec(params: &[&str]) -> AgentSpec {
    AgentSpec {
        project: "demo".to_owned(),
        name: "review".to_owned(),
        source: PathBuf::new(),
        purpose: None,
        runner: Runner::Claude,
        model: None,
        schedule: None,
        timezone: ScheduleTz::Utc,
        workdir: "/tmp/repo".into(),
        prompt: None,
        command: None,
        allowed_tools: None,
        disallowed_tools: None,
        append_system_prompt: None,
        add_dirs: Vec::new(),
        params: params
            .iter()
            .map(|n| ParamSpec {
                name: (*n).to_owned(),
                required: false,
                default: None,
                description: None,
            })
            .collect(),
        requires_mcp: Vec::new(),
        mcp_config: None,
        env: std::collections::BTreeMap::default(),
        env_file: None,
        database: false,
        max_concurrent: None,
        noop_retention_minutes: None,
        notify: None,
        notify_icon: None,
        notify_icon_failure: None,
        timeout_minutes: 30,
        concurrency: ConcurrencyPolicy::Forbid,
        isolation: Isolation::None,
        sandbox: CodexSandbox::Off,
        enabled: true,
        entrypoint: None,
        triggers: Vec::new(),
        allow_github_writes: false,
        plan: None,
        feature: None,
    }
}

fn run(id: &str, params: Option<&str>, parent: Option<&str>) -> Run {
    let mut run: Run = serde_json::from_str(&format!(
        r#"{{"id":"{id}","project":"demo","agent":"review","state":"pending","trigger":"manual",
           "parent_run_id":null,"params":null,"tmux_session":null,"log_path":null,"workdir":null,
           "model":null,"created_at":"2026-10-27T00:00:00Z","started_at":null,"finished_at":null,
           "exit_code":null,"cost_usd":null,"num_turns":null,"usage_json":null}}"#
    ))
    .unwrap();
    run.params = params.map(str::to_owned);
    run.parent_run_id = parent.map(str::to_owned);
    run
}

fn mapping() -> Mapping {
    Mapping::parse(MAP, Path::new("github.toml")).unwrap()
}

/// A fresh data root; the run's own dir is `<root>/<id>`.
fn data_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("agentd-ghaccount-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn no_origin(_: &Path) -> Option<String> {
    None
}

/// `gh auth token -u <login>` for the logins gh holds; records each ask.
struct FakeGh {
    has: Vec<&'static str>,
    asked: RefCell<Vec<String>>,
}

impl FakeGh {
    fn new(has: &[&'static str]) -> Self {
        Self {
            has: has.to_vec(),
            asked: RefCell::default(),
        }
    }

    fn token(&self, login: &str) -> Result<String, String> {
        self.asked.borrow_mut().push(login.to_owned());
        if self.has.contains(&login) {
            Ok(format!("gho_{login}"))
        } else {
            Err(format!(
                "no oauth token found for github.com account {login}"
            ))
        }
    }
}

fn signin(spec: &AgentSpec, run: &Run, root: &Path, gh: &FakeGh) -> Signin {
    decide(
        spec,
        run,
        &root.join(&run.id),
        Path::new("/tmp/repo"),
        Ok(Some(mapping())),
        &no_origin,
        &|l| gh.token(l),
    )
}

#[test]
fn a_pr_param_signs_the_run_in_as_its_repos_account() {
    let root = data_root("pr");
    let gh = FakeGh::new(&["acme-bot", "octocat"]);
    let spec = spec(&["pr"]);

    let acme = run(
        "r1",
        Some(r#"{"pr":"https://github.com/acme/gadgets/pull/12"}"#),
        None,
    );
    let got = signin(&spec, &acme, &root, &gh);
    assert_eq!(got.token.as_deref(), Some("gho_acme-bot"));
    assert_eq!(
        got.line.as_deref(),
        Some("github: acme-bot (org for acme/gadgets)")
    );
    assert_eq!(
        std::fs::read_to_string(root.join("r1").join(ACCOUNT_FILE)).unwrap(),
        "acme-bot"
    );

    let other = run("r2", Some(r#"{"pr":"octocat/hello#3"}"#), None);
    let got = signin(&spec, &other, &root, &gh);
    assert_eq!(got.token.as_deref(), Some("gho_octocat"));
    assert_eq!(
        got.line.as_deref(),
        Some("github: octocat (default for octocat/hello)")
    );

    let pinned = run("r3", Some(r#"{"pr":"acme/widgets#1"}"#), None);
    let got = signin(&spec, &pinned, &root, &gh);
    assert_eq!(
        got.line.as_deref(),
        Some("github: octocat (repo for acme/widgets)")
    );
    // The token never reaches the account file or the log line.
    assert!(!format!("{got:?}").contains("gho_"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn declared_params_come_first_then_the_rest() {
    let spec = spec(&["target", "pr"]);
    let params = r#"{"alpha":"globex/tools","pr":"acme/widgets#2","target":"notes"}"#;
    let found = find_repo(
        &spec,
        &run("r", Some(params), None),
        Path::new("/d/r"),
        Path::new("/w"),
        &no_origin,
    );
    assert_eq!(
        found,
        Some(Found::Repo(RepoRef::parse("acme/widgets").unwrap()))
    );
    // Undeclared params still count, after the declared ones.
    let found = find_repo(
        &spec,
        &run("r", Some(r#"{"alpha":"globex/tools"}"#), None),
        Path::new("/d/r"),
        Path::new("/w"),
        &no_origin,
    );
    assert_eq!(
        found,
        Some(Found::Repo(RepoRef::parse("globex/tools").unwrap()))
    );
}

#[test]
fn a_child_run_without_a_repo_takes_its_parents_account() {
    let root = data_root("parent");
    std::fs::create_dir_all(root.join("p1")).unwrap();
    std::fs::write(root.join("p1").join(ACCOUNT_FILE), "acme-bot\n").unwrap();
    let gh = FakeGh::new(&["acme-bot"]);
    let child = run("c1", None, Some("p1"));
    let got = signin(&spec(&[]), &child, &root, &gh);
    assert_eq!(got.token.as_deref(), Some("gho_acme-bot"));
    assert_eq!(
        got.line.as_deref(),
        Some("github: acme-bot (parent for run p1)")
    );
    // Its own repo beats the parent's account.
    let own = run("c2", Some(r#"{"repo":"octocat/hello"}"#), Some("p1"));
    let got = signin(&spec(&[]), &own, &root, &FakeGh::new(&["octocat"]));
    assert_eq!(got.token.as_deref(), Some("gho_octocat"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_workdirs_origin_is_the_last_resort() {
    let root = data_root("origin");
    let gh = FakeGh::new(&["octocat"]);
    let origin = |_: &Path| Some("git@github.com:acme/widgets.git".to_owned());
    let r = run("o1", None, None);
    let got = decide(
        &spec(&[]),
        &r,
        &root.join("o1"),
        Path::new("/w"),
        Ok(Some(mapping())),
        &origin,
        &|l| gh.token(l),
    );
    assert_eq!(
        got.line.as_deref(),
        Some("github: octocat (repo for acme/widgets)")
    );
    let elsewhere = |_: &Path| Some("https://gitlab.com/acme/widgets.git".to_owned());
    let got = decide(
        &spec(&[]),
        &r,
        &root.join("o1"),
        Path::new("/w"),
        Ok(Some(mapping())),
        &elsewhere,
        &|l| gh.token(l),
    );
    assert!(got.token.is_none() && got.line.is_none(), "{got:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn no_repo_no_file_or_no_match_leaves_gh_alone() {
    let root = data_root("none");
    let gh = FakeGh::new(&["acme-bot", "octocat"]);
    let plain = run("n1", Some(r#"{"topic":"weekly notes"}"#), None);
    let got = signin(&spec(&[]), &plain, &root, &gh);
    assert!(got.token.is_none() && got.line.is_none(), "{got:?}");

    let pr = run("n2", Some(r#"{"pr":"acme/gadgets#1"}"#), None);
    let got = decide(
        &spec(&[]),
        &pr,
        &root.join("n2"),
        Path::new("/w"),
        Ok(None),
        &no_origin,
        &|l| gh.token(l),
    );
    assert!(got.token.is_none() && got.line.is_none(), "{got:?}");

    let orgs_only =
        Mapping::parse("[orgs]\nacme = \"acme-bot\"\n", Path::new("github.toml")).unwrap();
    let other = run("n3", Some(r#"{"pr":"octocat/hello#1"}"#), None);
    let got = decide(
        &spec(&[]),
        &other,
        &root.join("n3"),
        Path::new("/w"),
        Ok(Some(orgs_only)),
        &no_origin,
        &|l| gh.token(l),
    );
    assert!(got.token.is_none(), "{got:?}");
    assert_eq!(
        got.line.as_deref(),
        Some("github: no account mapped for octocat/hello; using gh's own account")
    );
    assert!(gh.asked.borrow().is_empty());
    assert!(!root.join("n3").join(ACCOUNT_FILE).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_failure_is_one_line_and_never_a_token() {
    let root = data_root("fail");
    let gh = FakeGh::new(&[]);
    let pr = run("f1", Some(r#"{"pr":"acme/gadgets#1"}"#), None);
    let got = signin(&spec(&[]), &pr, &root, &gh);
    assert!(got.token.is_none());
    let line = got.line.unwrap();
    assert!(
        line.starts_with("github: no token for acme-bot (org for acme/gadgets): no oauth token"),
        "{line}"
    );
    assert!(!root.join("f1").join(ACCOUNT_FILE).exists());

    let bad = Err(Error {
        path: "/cfg/beagle/github.toml".into(),
        line: Some(4),
        message: "expected `=`".into(),
    });
    let got = decide(
        &spec(&[]),
        &pr,
        &root.join("f1"),
        Path::new("/w"),
        bad,
        &no_origin,
        &|l| gh.token(l),
    );
    assert!(got.token.is_none());
    assert_eq!(
        got.line.as_deref(),
        Some("github: /cfg/beagle/github.toml:4: expected `=`; using gh's own account")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_token_the_manifest_sets_wins() {
    let root = data_root("preset");
    let gh = FakeGh::new(&["acme-bot"]);
    let pr = run("m1", Some(r#"{"pr":"acme/gadgets#1"}"#), None);
    let mut with_env = spec(&[]);
    with_env
        .env
        .insert("GH_TOKEN".to_owned(), "from-manifest".to_owned());
    let got = signin(&with_env, &pr, &root, &gh);
    assert!(got.token.is_none());
    assert_eq!(
        got.line.as_deref(),
        Some("github: GH_TOKEN kept from the manifest's env")
    );

    let file = root.join("secrets.env");
    std::fs::write(&file, "# secrets\nexport GITHUB_TOKEN = x\n").unwrap();
    let mut with_file = spec(&[]);
    with_file.env_file = Some(file.clone());
    let got = signin(&with_file, &pr, &root, &gh);
    assert_eq!(
        got.line.as_deref(),
        Some("github: GH_TOKEN kept from the manifest's env_file")
    );
    std::fs::write(&file, "GH_TOKENS=1\nOTHER=GH_TOKEN=2\n").unwrap();
    assert_eq!(
        signin(&with_file, &pr, &root, &gh).token.as_deref(),
        Some("gho_acme-bot")
    );
    assert_eq!(gh.asked.borrow().len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_token_goes_in_the_private_file_and_the_guard_stays() {
    let mut s = spec(&[]);
    s.allow_github_writes = false;
    let r = run("t1", None, None);
    let mut env = crate::runenv::env_exports(&s, &r, Path::new("/d/t1"), "t1", None).unwrap();
    let before = env.shell(Path::new("/d/t1/run.env"));
    env.add_github_token("gho_secret");
    assert!(
        env.body.contains("export GH_TOKEN='gho_secret'"),
        "{}",
        env.body
    );
    let shell = env.shell(Path::new("/d/t1/run.env"));
    assert_eq!(shell, before);
    assert!(!shell.contains("gho_secret"), "{shell}");
    // The gh write guard is still first on PATH.
    assert!(shell.contains("lib/ghguard'"), "{shell}");
}
