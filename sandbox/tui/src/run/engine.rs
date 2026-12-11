//! The podman side of a run: the machine, bringing the sandbox up (built
//! on [`crate::net::podman`]), the execs into the agent and the teardown.
//! Every call goes through [`Runtime`], so tests use a fake.
//!
//! ```text
//! machine inspect/start ─▶ image exists (agent) ─▶ net::podman: run files, proxy image,
//!   network, squid, pod ─▶ agent (+ out/, scout/, plan.md, /work volume, limits, env)
//! exec -i -u agent -w /work --env NAME… sbx-<id>-agent <cmd…>
//! down: pod rm, rm squid, network rm, volume rm ─▶ machine stop when no sbx-* pod is left
//! ```

use std::ffi::OsString;
use std::path::Path;

use super::folder::Layout;
use crate::budget::Limits;
use crate::image::Runtime;
use crate::net::podman::{
    agent_run_with, down_commands, ensure_proxy_image, network_create, plan_allow, pod_create,
    proxy_tag, squid_run, write_run_files,
};
use crate::net::Names;

/// The runtime binary.
pub(crate) const PODMAN: &str = "podman";

/// Default container limits (`sandbox/docs/design.md`, "Components").
const MEMORY: &str = "4g";
const CPUS: u32 = 4;
const PIDS: u32 = 512;

/// Where the run folder's parts appear in the agent container.
pub(crate) const OUT: &str = "/sandbox/out";
pub(crate) const SCOUT: &str = "/sandbox/scout";
pub(crate) const PLAN: &str = "/sandbox/plan.md";
/// The repo, on a volume of its own (the root filesystem is read-only).
pub(crate) const WORK: &str = "/work";

/// Runs podman with its output captured (the runner's log stays
/// readable); on a failure the error carries what podman said.
pub(crate) fn podman(rt: &mut dyn Runtime, args: &[OsString]) -> Result<(), String> {
    let shown = || {
        args.iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    };
    match rt.output(PODMAN, args) {
        Ok((Some(0), _)) => Ok(()),
        Ok((code, text)) => Err(format!(
            "`{PODMAN} {}` {}: {}",
            shown(),
            code.map_or_else(|| "was killed".to_owned(), |c| format!("exited {c}")),
            text.trim()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!(
            "{PODMAN} not found; install it (`brew install podman`), then `{PODMAN} machine init`"
        )),
        Err(e) => Err(format!("run {PODMAN}: {e}")),
    }
}

fn os(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// `-v <host>:<container>:<opts>`.
fn mount(host: &Path, container: &str, opts: &str) -> [OsString; 2] {
    let mut v = host.as_os_str().to_owned();
    v.push(format!(":{container}:{opts}"));
    ["--volume".into(), v]
}

/// The repo volume, `sbx-<id>-work`.
pub(crate) fn work_volume(n: &Names) -> String {
    format!("sbx-{}-work", n.id)
}

/// The agent's options beyond [`crate::net::podman::agent_run`]: the run
/// folder's mounts, the repo volume, the limits and the policy hook's
/// environment.
pub(crate) fn agent_extra(n: &Names, layout: &Layout, limits: &Limits) -> Vec<OsString> {
    let mut a = Vec::new();
    a.extend(mount(&layout.out(), OUT, "U"));
    a.extend(mount(&layout.scout(), SCOUT, "U"));
    a.extend(mount(&layout.plan(), PLAN, "ro"));
    a.push("--volume".into());
    a.push(format!("{}:{WORK}:U", work_volume(n)).into());
    a.push("--memory".into());
    a.push(limits.memory.as_deref().unwrap_or(MEMORY).into());
    a.push("--cpus".into());
    a.push(limits.cpus.unwrap_or(CPUS).to_string().into());
    a.push("--pids-limit".into());
    a.push(PIDS.to_string().into());
    for (key, value) in [
        ("BEAGLE_SANDBOX_OUT", OUT),
        ("BEAGLE_SANDBOX_ID", n.id.as_str()),
        ("BEAGLE_SANDBOX_REPO", WORK),
    ] {
        a.push("--env".into());
        a.push(format!("{key}={value}").into());
    }
    a
}

/// The machine's state (`running`, `stopped`, …), `None` when podman or
/// the machine can't be asked.
pub(crate) fn machine_state(rt: &mut dyn Runtime) -> Option<String> {
    match rt.output(
        PODMAN,
        &os(&["machine", "inspect", "--format", "{{.State}}"]),
    ) {
        Ok((Some(0), text)) => text.lines().next().map(|l| l.trim().to_lowercase()),
        _ => None,
    }
}

/// Starts the machine unless it is running.
pub(crate) fn ensure_machine(rt: &mut dyn Runtime) -> Result<bool, String> {
    if machine_state(rt).as_deref() == Some("running") {
        return Ok(false);
    }
    podman(rt, &os(&["machine", "start"])).map(|()| true)
}

/// Brings sandbox `n` up: the agent image must exist; the proxy image is
/// built if missing; then network, squid, pod and agent. On a failure it
/// tears down what it made.
pub(crate) fn up(
    rt: &mut dyn Runtime,
    n: &Names,
    layout: &Layout,
    plan_text: &str,
    agent_image: &str,
    limits: &Limits,
) -> Result<(), String> {
    let hosts = plan_allow(plan_text)?;
    write_run_files(&layout.root, &n.id, &hosts)
        .map_err(|e| format!("write {}: {e}", layout.root.display()))?;
    if !matches!(
        rt.run(PODMAN, &os(&["image", "exists", agent_image])),
        Ok(Some(0))
    ) {
        let flag = if agent_image.contains("browser") {
            " --browser"
        } else {
            ""
        };
        return Err(format!(
            "the image {agent_image} isn't built: run `beagle sandbox image build{flag}`"
        ));
    }
    let proxy = proxy_tag();
    ensure_proxy_image(rt, &proxy)?;
    let steps = [
        network_create(n),
        squid_run(n, &layout.root, &proxy),
        pod_create(n),
        agent_run_with(n, agent_image, &agent_extra(n, layout, limits)),
    ];
    if let Err(e) = steps.iter().try_for_each(|s| podman(rt, s)) {
        let _ = down(rt, n);
        return Err(e);
    }
    Ok(())
}

/// `podman exec` into the agent as `agent` in `/work`, with each
/// credential's `--env NAME`, running `cmd`.
pub(crate) fn exec_args(n: &Names, env_args: &[OsString], cmd: &[&str]) -> Vec<OsString> {
    let mut a = os(&["exec", "--interactive", "--user", "agent", "--workdir"]);
    // `git clone` makes /work's contents; the volume itself always exists.
    a.push(WORK.into());
    a.extend_from_slice(env_args);
    a.push(n.agent().into());
    a.extend(cmd.iter().map(OsString::from));
    a
}

/// One round: the prompt arrives on stdin.
pub(crate) const CLAUDE: &[&str] = &[
    "claude",
    "-p",
    "--output-format",
    "stream-json",
    "--verbose",
];

/// [`CLAUDE`] with the plan's `--model`/`--effort` flags
/// ([`crate::plan::Claude::args`]).
pub(crate) fn claude_cmd(choice: &crate::plan::Claude) -> Vec<String> {
    CLAUDE
        .iter()
        .map(|s| (*s).to_owned())
        .chain(choice.args())
        .collect()
}

/// Clones the plan's repo into `/work` through the proxy.
pub(crate) fn clone_cmd(url: &str, base: &str) -> Vec<String> {
    ["git", "clone", "--branch", base, "--", url, WORK]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

/// Teardown: pod, proxy, network and repo volume; each ignores what is
/// already gone. Returns the failures.
pub(crate) fn down(rt: &mut dyn Runtime, n: &Names) -> Vec<String> {
    let mut failures = Vec::new();
    let mut steps = down_commands(n);
    steps.push(os(&["volume", "rm", "--force", &work_volume(n)]));
    for s in steps {
        let is_network = s.first().is_some_and(|w| w == "network");
        let is_volume = s.first().is_some_and(|w| w == "volume");
        let gone = if is_network {
            !exists(rt, &["network", "exists", &n.network()])
        } else if is_volume {
            !exists(rt, &["volume", "exists", &work_volume(n)])
        } else {
            false
        };
        if gone {
            continue;
        }
        if let Err(e) = podman(rt, &s) {
            failures.push(e);
        }
    }
    failures
}

fn exists(rt: &mut dyn Runtime, words: &[&str]) -> bool {
    matches!(rt.run(PODMAN, &os(words)), Ok(Some(0)))
}

/// The sandbox pods still on the machine (`sbx-*`).
pub(crate) fn live_pods(rt: &mut dyn Runtime) -> Result<Vec<String>, String> {
    match rt.output(PODMAN, &os(&["pod", "ps", "--format", "{{.Name}}"])) {
        Ok((Some(0), text)) => Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("sbx-"))
            .map(str::to_owned)
            .collect()),
        Ok((code, text)) => Err(format!(
            "`podman pod ps` exited {}: {}",
            code.map_or_else(|| "on a signal".to_owned(), |c| c.to_string()),
            text.trim()
        )),
        Err(e) => Err(format!("run podman: {e}")),
    }
}

/// After a run: stops the machine when no sandbox pod is left. Returns
/// what it did or why not, for the log.
pub(crate) fn stop_machine_if_idle(rt: &mut dyn Runtime) -> String {
    match live_pods(rt) {
        Ok(pods) if pods.is_empty() => match podman(rt, &os(&["machine", "stop"])) {
            Ok(()) => "stopped the podman machine: no other sandbox is running".to_owned(),
            Err(e) => format!("couldn't stop the podman machine: {e}"),
        },
        Ok(pods) => format!(
            "left the podman machine running: {} still up ({})",
            if pods.len() == 1 {
                "1 other sandbox is"
            } else {
                "other sandboxes are"
            },
            pods.join(", ")
        ),
        Err(e) => format!("left the podman machine running: can't list its pods ({e})"),
    }
}
