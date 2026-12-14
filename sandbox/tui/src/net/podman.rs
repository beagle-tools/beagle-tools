//! The podman side of the sandbox network: the commands that create and
//! remove the internal network, the squid proxy and the agent pod, and the
//! hidden `beagle sandbox net up|down <id>` that runs them so the network
//! can be checked by hand before the runner (`run`) exists.
//!
//! ```text
//! net up <id> [plan] ─▶ run folder: net/{squid.conf,allow.txt,block.txt}, logs/
//!                    ─▶ podman image exists / build beagle-sandbox-proxy:<version>
//!                    ─▶ podman network create --internal sbx-<id>-net
//!                    ─▶ podman run sbx-<id>-squid  (podman + internal nets, --dns)
//!                    ─▶ podman pod create sbx-<id> (internal net only)
//!                    ─▶ podman run sbx-<id>-agent  (in the pod, HTTP(S)_PROXY)
//! net down <id>      ─▶ pod rm, rm squid, network rm
//! ```
//!
//! Every call goes through [`Runtime`], so tests check the commands and
//! never run podman.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::{
    allowlist, plan_hosts, squid_conf, toolchain_hosts, Names, EMPTY_BLOCKLIST, LIST_ACL,
    PROXY_CONTAINERFILE,
};
use crate::image::{self, Runtime};
use crate::PROGRAM;

/// The runtime binary.
const PODMAN: &str = "podman";

/// The DNS server the proxy uses: gvproxy's, inside `podman machine`. On an
/// internal network aardvark-dns won't resolve outside names, so without it
/// every request is a 503 (scout task 1).
pub(crate) const PODMAN_DNS: &str = "192.168.127.1";

/// The proxy image name; the tag is the beagle version.
const PROXY_IMAGE: &str = "beagle-sandbox-proxy";

/// Where the proxy reads its config and writes its log, in the container.
pub(crate) const CONF_DIR: &str = "/etc/squid/beagle";
const LOG_DIR: &str = "/var/log/beagle";

/// `beagle-sandbox-proxy:<version>`.
pub(crate) fn proxy_tag() -> String {
    format!("{PROXY_IMAGE}:{}", env!("CARGO_PKG_VERSION"))
}

/// The run folder, `<home>/.local/state/beagle/sandbox/<id>`.
pub(crate) fn run_dir(home: &Path, id: &str) -> PathBuf {
    crate::host::runs_root(home).join(id)
}

/// Strings → podman arguments.
fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// `-v <host>:<container>[:<opts>]`.
fn volume(host: &Path, container: &str, opts: &str) -> OsString {
    let mut v = host.as_os_str().to_owned();
    v.push(":");
    v.push(container);
    if !opts.is_empty() {
        v.push(":");
        v.push(opts);
    }
    v
}

/// `podman network create --internal sbx-<id>-net`.
pub(crate) fn network_create(n: &Names) -> Vec<OsString> {
    args(&["network", "create", "--internal", &n.network()])
}

/// The proxy container: on the `podman` network (the way out) and the
/// sandbox's internal one, gvproxy's DNS, config read-only, log folder
/// read-write. `--init` so squid isn't PID 1 (as PID 1 it refuses
/// `squid -k reconfigure`).
pub(crate) fn squid_run(n: &Names, run: &Path, proxy_image: &str) -> Vec<OsString> {
    let mut a = args(&[
        "run",
        "--detach",
        "--init",
        "--name",
        &n.squid(),
        "--network",
        "podman",
        "--network",
        &n.network(),
        "--dns",
        PODMAN_DNS,
        "--read-only",
        "--cap-drop=all",
        "--security-opt",
        "no-new-privileges",
        "--volume",
    ]);
    a.push(volume(&run.join("net"), CONF_DIR, "ro"));
    a.push("--volume".into());
    a.push(volume(&run.join("logs"), LOG_DIR, ""));
    a.push(proxy_image.into());
    a
}

/// `podman pod create` on the internal network only: pod members share one
/// network namespace, so the pod has no route out but the proxy.
pub(crate) fn pod_create(n: &Names) -> Vec<OsString> {
    args(&[
        "pod",
        "create",
        "--name",
        &n.pod(),
        "--network",
        &n.network(),
    ])
}

/// The agent container, in the pod, hardened, with the proxy set in both
/// spellings tools read.
pub(crate) fn agent_run(n: &Names, agent_image: &str) -> Vec<OsString> {
    agent_run_with(n, agent_image, &[])
}

/// [`agent_run`] with `extra` options (the runner's mounts, limits and
/// environment) before the image.
pub(crate) fn agent_run_with(n: &Names, agent_image: &str, extra: &[OsString]) -> Vec<OsString> {
    let proxy = n.proxy_url();
    let mut a = args(&[
        "run",
        "--detach",
        "--pod",
        &n.pod(),
        "--name",
        &n.agent(),
        "--read-only",
        "--cap-drop=all",
        "--security-opt",
        "no-new-privileges",
        "--tmpfs",
        "/tmp",
        "--tmpfs",
        "/home/agent:U",
    ]);
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        a.push("--env".into());
        a.push(format!("{key}={proxy}").into());
    }
    for key in ["NO_PROXY", "no_proxy"] {
        a.push("--env".into());
        a.push(format!("{key}=localhost,127.0.0.1").into());
    }
    a.extend_from_slice(extra);
    a.push(agent_image.into());
    a
}

/// Teardown, in order; each ignores what is already gone. `--time 1`:
/// nothing in the containers needs a clean shutdown (the repo volume goes
/// too, and squid would wait 30 s for open tunnels).
pub(crate) fn down_commands(n: &Names) -> Vec<Vec<OsString>> {
    vec![
        args(&["pod", "rm", "--force", "--ignore", "--time", "1", &n.pod()]),
        args(&["rm", "--force", "--ignore", "--time", "1", &n.squid()]),
        args(&["network", "rm", "--force", &n.network()]),
    ]
}

/// Writes `net/squid.conf` and its list helper `net/list-acl.sh`, and `net/allow.txt` (seeded from the defaults
/// and the plan) and `net/block.txt` unless they exist, so a domain allowed
/// or blocked live survives a restart, and `logs/`.
pub(crate) fn write_run_files(run: &Path, id: &str, extra: &[String]) -> io::Result<()> {
    let net = run.join("net");
    fs::create_dir_all(&net)?;
    fs::create_dir_all(run.join("logs"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(run, fs::Permissions::from_mode(0o700))?;
    }
    fs::write(net.join("squid.conf"), squid_conf(id))?;
    fs::write(net.join(super::reload::HELPER), LIST_ACL)?;
    let allow = net.join("allow.txt");
    if !allow.exists() {
        fs::write(allow, allowlist(extra))?;
    }
    let block = net.join("block.txt");
    if !block.exists() {
        fs::write(block, EMPTY_BLOCKLIST)?;
    }
    Ok(())
}

/// Runs podman; `Err` carries the message to print.
pub(crate) fn podman(runtime: &mut dyn Runtime, a: &[OsString]) -> Result<(), String> {
    let shown = || {
        a.iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    };
    match runtime.run(PODMAN, a) {
        Ok(Some(0)) => Ok(()),
        Ok(code) => Err(format!(
            "`{PODMAN} {}` {}; is the machine up? `{PODMAN} machine start`",
            shown(),
            code.map_or_else(|| "was killed".to_owned(), |c| format!("exited {c}"))
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(format!(
            "{PODMAN} not found; install it (`brew install podman`), then `{PODMAN} machine init` and `{PODMAN} machine start`"
        )),
        Err(e) => Err(format!("run {PODMAN}: {e}")),
    }
}

/// Builds the proxy image unless it exists.
pub(crate) fn ensure_proxy_image(runtime: &mut dyn Runtime, tag: &str) -> Result<(), String> {
    if matches!(
        runtime.run(PODMAN, &args(&["image", "exists", tag])),
        Ok(Some(0))
    ) {
        return Ok(());
    }
    let context = crate::host::build_dir("beagle-sandbox-proxy-")
        .map_err(|e| format!("create a build dir: {e}"))?;
    fs::write(context.path().join("Containerfile"), PROXY_CONTAINERFILE)
        .map_err(|e| format!("write the proxy Containerfile: {e}"))?;
    let file = context.path().join("Containerfile");
    let mut build = args(&["build", "--tag", tag, "--file"]);
    build.push(file.into_os_string());
    build.push(context.path().as_os_str().to_owned());
    podman(runtime, &build)
}

/// The hosts a plan adds to the defaults: its toolchains' registries
/// ([`toolchain_hosts`]), its `## Network`, and for a plan with an `AWS:`
/// line in `## May`, its regions' STS and service endpoints
/// (`crate::aws::plan`).
pub(crate) fn plan_allow(text: &str) -> Result<Vec<String>, String> {
    let mut hosts = toolchain_hosts(&crate::plan::toolchains(text));
    hosts.extend(plan_hosts(text)?);
    if let Some(access) = crate::aws::plan::access(text)? {
        hosts.extend(access.hosts());
    }
    Ok(hosts)
}

/// `net up <id> [plan]`: the run files, then the network, proxy, pod and
/// agent. On a failure it tears down what it made.
pub(crate) fn up(
    runtime: &mut dyn Runtime,
    home: &Path,
    id: &str,
    plan_text: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let extra = match plan_text.map(plan_allow).transpose() {
        Ok(hosts) => hosts.unwrap_or_default(),
        Err(e) => {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            return ExitCode::from(2);
        }
    };
    let n = Names::new(id);
    let run = run_dir(home, id);
    if let Err(e) = write_run_files(&run, id, &extra) {
        let _ = writeln!(err, "{PROGRAM}: write {}: {e}", run.display());
        return ExitCode::FAILURE;
    }
    let proxy = proxy_tag();
    // The plan's image (`browser = true` / `toolchains = [...]` → a
    // variant); it must be built already (`image build [--browser]
    // [--toolchains <list>]`).
    let agent_image = plan_text
        .map_or(image::Variant::BASE, image::Variant::for_plan)
        .tag();
    let steps = [
        network_create(&n),
        squid_run(&n, &run, &proxy),
        pod_create(&n),
        agent_run(&n, &agent_image),
    ];
    let result = ensure_proxy_image(runtime, &proxy)
        .and_then(|()| steps.iter().try_for_each(|s| podman(runtime, s)));
    if let Err(e) = result {
        let _ = writeln!(err, "{PROGRAM}: {e}");
        for s in down_commands(&n) {
            let _ = runtime.run(PODMAN, &s);
        }
        return ExitCode::FAILURE;
    }
    let _ = writeln!(
        out,
        "sandbox {id}: network {} up; agent {} reaches the internet only through {}\n\
         access log: {}\n\
         try: {PODMAN} exec {} curl -sS https://api.github.com/zen\n\
         tear down: beagle sandbox net down {id}",
        n.network(),
        n.agent(),
        n.proxy_url(),
        run.join("logs/proxy-access.log").display(),
        n.agent(),
    );
    ExitCode::SUCCESS
}

/// `net down <id>`: removes the pod, the proxy and the network. The run
/// folder stays.
pub(crate) fn down(
    runtime: &mut dyn Runtime,
    id: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let n = Names::new(id);
    let mut failed = false;
    for s in down_commands(&n) {
        // `network rm` fails on a network that is already gone.
        if s.first().is_some_and(|w| w == "network")
            && !matches!(
                runtime.run(PODMAN, &args(&["network", "exists", &n.network()])),
                Ok(Some(0))
            )
        {
            continue;
        }
        if let Err(e) = podman(runtime, &s) {
            let _ = writeln!(err, "{PROGRAM}: {e}");
            failed = true;
        }
    }
    if failed {
        return ExitCode::FAILURE;
    }
    let _ = writeln!(out, "sandbox {id}: network down");
    ExitCode::SUCCESS
}
