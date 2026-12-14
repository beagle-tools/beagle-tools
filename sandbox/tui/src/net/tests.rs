//! Tests for the sandbox network: the rendered allowlist and squid config,
//! and the podman commands `net up` / `net down` run, against a fake
//! runtime. Never runs podman.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::ffi::OsString;
use std::fs;
use std::io;
use std::process::ExitCode;

use super::podman::{self, PODMAN_DNS};
use super::{
    allowlist, plan_hosts, squid_conf, toolchain_hosts, Names, DEFAULT_ALLOW, PROXY_CONTAINERFILE,
};
use crate::image::Runtime;

const EXAMPLE: &str = include_str!("../../../examples/plan.md");

/// Records every call; answers each with `answer(args)`.
struct Fake {
    calls: Vec<Vec<String>>,
    answer: fn(&[String]) -> io::Result<Option<i32>>,
}

impl Runtime for Fake {
    fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<Option<i32>> {
        assert_eq!(program, "podman");
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let answer = (self.answer)(&args);
        self.calls.push(args);
        answer
    }
}

fn fake(answer: fn(&[String]) -> io::Result<Option<i32>>) -> Fake {
    Fake {
        calls: Vec::new(),
        answer,
    }
}

fn plan_with_network(network: &str) -> String {
    format!(
        "+++\ntitle = \"t\"\n+++\n\n## Goal\n\ng\n\n## Network\n\n{network}\n\n## Budget\n\nb\n"
    )
}

fn hosts(network: &str) -> Result<Vec<String>, String> {
    plan_hosts(&plan_with_network(network))
}

fn lines(list: &str) -> Vec<&str> {
    list.lines().filter(|l| !l.starts_with('#')).collect()
}

/// The words right after `flag`, every time it appears.
fn values<'a>(call: &'a [String], flag: &str) -> Vec<&'a str> {
    call.windows(2)
        .filter(|w| w[0] == flag)
        .map(|w| w[1].as_str())
        .collect()
}

#[test]
fn plan_network_hosts_are_read_from_the_section() {
    assert_eq!(
        plan_hosts(EXAMPLE).unwrap(),
        vec!["docs.rs", "static.crates.io"]
    );
    assert_eq!(hosts("defaults only").unwrap(), Vec::<String>::new());
    assert_eq!(
        hosts("- `*.Example.com`\n- docs.rs (for the crate docs).\n<!-- old.example.org -->")
            .unwrap(),
        vec![".example.com", "docs.rs"]
    );
    assert_eq!(plan_hosts("## Goal\n\ng\n").unwrap(), Vec::<String>::new());
    for bad in ["10.0.0.1", "exa_mple.com", "-bad.com", "a..b"] {
        let e = hosts(bad).unwrap_err();
        assert!(e.contains("is not a host name"), "{bad}: {e}");
    }
}

#[test]
fn allowlist_has_the_defaults_then_the_plan_hosts_without_overlaps() {
    let list = allowlist(&[
        "docs.rs".to_owned(),
        "github.com".to_owned(),
        "raw.githubusercontent.com".to_owned(),
        ".amazonaws.com".to_owned(),
    ]);
    let got = lines(&list);
    for host in [
        "github.com",
        "api.github.com",
        ".githubusercontent.com",
        "api.anthropic.com",
        "registry.npmjs.org",
        "pypi.org",
        "files.pythonhosted.org",
        "crates.io",
        "index.crates.io",
        "static.crates.io",
        "docs.rs",
        ".amazonaws.com",
    ] {
        assert!(got.contains(&host), "{host} missing from {got:?}");
    }
    // Covered by `.githubusercontent.com` / `.amazonaws.com`, or a duplicate.
    assert!(!got.contains(&"raw.githubusercontent.com"));
    assert!(!got.contains(&"sts.amazonaws.com"));
    assert_eq!(got.iter().filter(|h| **h == "github.com").count(), 1);
    assert_eq!(lines(&allowlist(&[])), DEFAULT_ALLOW);
}

#[test]
fn toolchain_registries_are_allowed_only_for_plans_that_list_them() {
    let go_tf = [
        "proxy.golang.org",
        "sum.golang.org",
        "registry.terraform.io",
        "releases.hashicorp.com",
    ];
    for host in go_tf {
        assert!(!DEFAULT_ALLOW.contains(&host), "{host} is not a default");
    }
    assert_eq!(toolchain_hosts(&["go", "terraform"]), go_tf);
    assert_eq!(toolchain_hosts(&["pnpm"]), ["registry.npmjs.org"]);
    assert_eq!(toolchain_hosts(&["rust", "python"]), Vec::<String>::new());
    assert_eq!(toolchain_hosts(&["go", "go"]).len(), 2);

    let plan = |front: &str| EXAMPLE.replacen("toolchains = [\"rust\"]", front, 1);
    let hosts =
        podman::plan_allow(&plan("toolchains = [\"rust\", \"go\", \"terraform\"]")).unwrap();
    for host in go_tf {
        assert!(hosts.iter().any(|h| h == host), "{host} missing: {hosts:?}");
    }
    let hosts = podman::plan_allow(&plan("toolchains = [\"rust\"]")).unwrap();
    for host in go_tf {
        assert!(
            !hosts.iter().any(|h| h == host),
            "{host} without go/terraform: {hosts:?}"
        );
    }
}

#[test]
fn squid_conf_denies_by_default_and_logs_json() {
    let conf = squid_conf("demo-1a2b");
    assert!(
        conf.contains(&format!("\ndns_nameservers {PODMAN_DNS}\n")),
        "squid must not ask the internal network's DNS"
    );
    assert!(!conf.contains("@SANDBOX_ID@"));
    assert!(conf.contains("visible_hostname sbx-demo-1a2b-squid"));
    let access: Vec<&str> = conf
        .lines()
        .filter(|l| l.starts_with("http_access"))
        .collect();
    assert_eq!(
        access,
        [
            "http_access deny !CONNECT",
            "http_access deny !SSL_ports",
            "http_access deny blocked",
            "http_access deny private_dst",
            "http_access allow allowed",
            "http_access deny all",
        ]
    );
    assert!(conf.contains("acl allowed external allow_list"));
    assert!(conf.contains("access_log stdio:/var/log/beagle/proxy-access.log beagle"));
    assert!(!conf.contains("ssl_bump"), "no TLS interception");
    let format = conf
        .lines()
        .find_map(|l| l.strip_prefix("logformat beagle "))
        .unwrap();
    assert!(format.starts_with('{') && format.ends_with('}'));
    assert!(PROXY_CONTAINERFILE.contains("USER proxy"));
}

#[test]
fn net_up_writes_the_run_files_and_runs_podman_in_order() {
    let home = tempfile::tempdir().unwrap();
    let mut rt = fake(|_| Ok(Some(0)));
    let plan = plan_with_network("docs.rs");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = podman::up(
        &mut rt,
        home.path(),
        "demo-1a2b",
        Some(&plan),
        &mut out,
        &mut err,
    );
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));

    let run = podman::run_dir(home.path(), "demo-1a2b");
    assert!(run.ends_with(".local/state/beagle/sandbox/demo-1a2b"));
    let allow = fs::read_to_string(run.join("net/allow.txt")).unwrap();
    assert!(lines(&allow).contains(&"docs.rs"));
    assert!(fs::read_to_string(run.join("net/squid.conf"))
        .unwrap()
        .contains("sbx-demo-1a2b-squid"));
    assert!(run.join("net/block.txt").exists() && run.join("logs").is_dir());

    let firsts: Vec<String> = rt.calls.iter().map(|c| c[..2].join(" ")).collect();
    assert_eq!(
        firsts,
        [
            "image exists",
            "network create",
            "run --detach",
            "pod create",
            "run --detach"
        ]
    );
    let n = Names::new("demo-1a2b");
    assert_eq!(
        rt.calls[1],
        ["network", "create", "--internal", "sbx-demo-1a2b-net"]
    );

    let squid = &rt.calls[2];
    assert_eq!(values(squid, "--name"), ["sbx-demo-1a2b-squid"]);
    assert_eq!(values(squid, "--network"), ["podman", "sbx-demo-1a2b-net"]);
    assert_eq!(values(squid, "--dns"), [PODMAN_DNS]);
    assert!(squid.contains(&"--init".to_owned()));
    let vols = values(squid, "--volume");
    assert_eq!(
        vols[0],
        format!("{}:/etc/squid/beagle:ro", run.join("net").display())
    );
    assert_eq!(
        vols[1],
        format!("{}:/var/log/beagle", run.join("logs").display())
    );
    assert_eq!(squid.last().unwrap(), &podman::proxy_tag());

    assert_eq!(
        rt.calls[3],
        [
            "pod",
            "create",
            "--name",
            "sbx-demo-1a2b",
            "--network",
            "sbx-demo-1a2b-net"
        ]
    );
    let agent = &rt.calls[4];
    assert_eq!(values(agent, "--pod"), ["sbx-demo-1a2b"]);
    assert!(
        values(agent, "--network").is_empty(),
        "only the pod's network"
    );
    let env = values(agent, "--env");
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        assert!(
            env.contains(&format!("{key}={}", n.proxy_url()).as_str()),
            "{key}"
        );
    }
    assert_eq!(n.proxy_url(), "http://sbx-demo-1a2b-squid:3128");
    assert!(agent.contains(&"--cap-drop=all".to_owned()));
    assert_eq!(
        agent.last().unwrap(),
        &format!("beagle-sandbox:{}", env!("CARGO_PKG_VERSION"))
    );
    assert!(String::from_utf8(out).unwrap().contains("proxy-access.log"));
}

#[test]
fn net_up_builds_a_missing_proxy_image_and_keeps_a_live_blocklist() {
    let home = tempfile::tempdir().unwrap();
    let run = podman::run_dir(home.path(), "demo");
    fs::create_dir_all(run.join("net")).unwrap();
    fs::write(run.join("net/block.txt"), ".blocked.example\n").unwrap();
    let mut rt = fake(|a| Ok(Some(i32::from(a[0] == "image"))));
    let code = podman::up(
        &mut rt,
        home.path(),
        "demo",
        None,
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        rt.calls[1][..3],
        ["build", "--tag", podman::proxy_tag().as_str()]
    );
    assert_eq!(
        fs::read_to_string(run.join("net/block.txt")).unwrap(),
        ".blocked.example\n"
    );
}

#[test]
fn net_up_tears_down_after_a_failure() {
    let home = tempfile::tempdir().unwrap();
    let mut rt = fake(|a| Ok(Some(if a[..2] == ["pod", "create"] { 125 } else { 0 })));
    let mut err = Vec::new();
    let code = podman::up(
        &mut rt,
        home.path(),
        "demo",
        None,
        &mut Vec::new(),
        &mut err,
    );
    assert_eq!(code, ExitCode::FAILURE);
    let err = String::from_utf8(err).unwrap();
    assert!(
        err.contains("`podman pod create") && err.contains("exited 125"),
        "{err}"
    );
    let tail: Vec<String> = rt
        .calls
        .iter()
        .rev()
        .take(3)
        .map(|c| c[..2].join(" "))
        .collect();
    assert_eq!(tail, ["network rm", "rm --force", "pod rm"]);
}

#[test]
fn net_up_refuses_a_bad_network_section_before_touching_podman() {
    let home = tempfile::tempdir().unwrap();
    let mut rt = fake(|_| Ok(Some(0)));
    let plan = plan_with_network("10.0.0.1");
    let code = podman::up(
        &mut rt,
        home.path(),
        "demo",
        Some(&plan),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(rt.calls.len(), 0, "podman ran: {:?}", rt.calls);
}

#[test]
fn net_down_removes_pod_proxy_and_network() {
    let mut rt = fake(|_| Ok(Some(0)));
    let mut out = Vec::new();
    let code = podman::down(&mut rt, "demo", &mut out, &mut Vec::new());
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        rt.calls,
        [
            vec!["pod", "rm", "--force", "--ignore", "--time", "1", "sbx-demo"],
            vec!["rm", "--force", "--ignore", "--time", "1", "sbx-demo-squid"],
            vec!["network", "exists", "sbx-demo-net"],
            vec!["network", "rm", "--force", "sbx-demo-net"],
        ]
    );
    // An already-removed network is skipped, not an error.
    let mut rt = fake(|a| Ok(Some(i32::from(a[1] == "exists"))));
    assert_eq!(
        podman::down(&mut rt, "demo", &mut Vec::new(), &mut Vec::new()),
        ExitCode::SUCCESS
    );
    assert_eq!(rt.calls.len(), 3);
    // podman missing: say how to install it.
    let mut rt = fake(|_| Err(io::ErrorKind::NotFound.into()));
    let mut err = Vec::new();
    assert_eq!(
        podman::down(&mut rt, "demo", &mut Vec::new(), &mut err),
        ExitCode::FAILURE
    );
    assert!(String::from_utf8(err)
        .unwrap()
        .contains("brew install podman"));
}

#[test]
fn net_up_runs_the_browser_image_for_a_browser_plan() {
    let home = tempfile::tempdir().unwrap();
    let mut rt = fake(|_| Ok(Some(0)));
    let plan = plan_with_network("defaults only")
        .replace("title = \"t\"", "title = \"t\"\nbrowser = true");
    let code = podman::up(
        &mut rt,
        home.path(),
        "demo",
        Some(&plan),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        rt.calls.last().unwrap().last().unwrap(),
        &format!("beagle-sandbox-browser:{}", env!("CARGO_PKG_VERSION"))
    );
}
