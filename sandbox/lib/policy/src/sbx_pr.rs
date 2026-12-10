//! `sbx-pr`: the agent's stacked draft PRs, one per `## PRs` line of the
//! plan (`sandbox/docs/design.md`, "Stacked draft PRs").
//!
//! ```text
//! sbx-pr start NN-slug   branch sandbox/<id>/NN-slug from the previous stack branch
//!                        (the plan's base for the first); checks it out if it exists
//! sbx-pr open [NN-slug]  push it; open a draft PR based on the previous branch;
//!                        rewrite the stack table in every opened PR's body
//! sbx-pr restack         rebase each later branch onto the one before it, then
//!                        push the moved ones with --force-with-lease
//! sbx-pr status          the stack as it stands
//! ```
//!
//! It records what it did in `$BEAGLE_SANDBOX_OUT/stack.json`, which the
//! runner reads at a stop. Environment: `BEAGLE_SANDBOX_ID` (required; in
//! the container it must match the one the runner gave PID 1),
//! `BEAGLE_SANDBOX_REPO` (`/work`), `BEAGLE_SANDBOX_OUT` (`/sandbox/out`),
//! `BEAGLE_SANDBOX_PLAN` (`/sandbox/plan.md`). git and gh come from `PATH`.

mod restack;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use beagle_sandbox_policy::stack::{self, branch, Plan, Record};

const USAGE: &str = "usage: sbx-pr start NN-slug | open [NN-slug] | restack | status";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(
        args.first().map(String::as_str),
        None | Some("-h" | "--help" | "help")
    ) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let arg = args.get(1).map(String::as_str);
    let known = matches!(
        (args[0].as_str(), args.len()),
        ("start", 2) | ("open", 1 | 2) | ("restack" | "status", 1)
    );
    let result = if known {
        Ctx::load().and_then(|mut cx| match args[0].as_str() {
            "start" => cx.start(arg.unwrap_or_default()),
            "open" => cx.open(arg),
            "restack" => cx.restack(),
            _ => {
                print!("{}", cx.status());
                Ok(())
            }
        })
    } else {
        Err(USAGE.to_owned())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sbx-pr: {e}");
            ExitCode::FAILURE
        }
    }
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

/// The id the runner gave the container's first process, when it can be
/// read: the agent can change its own environment, not PID 1's.
fn pid1_id() -> Option<String> {
    let raw = std::fs::read("/proc/1/environ").ok()?;
    raw.split(|b| *b == 0).find_map(|kv| {
        std::str::from_utf8(kv)
            .ok()?
            .strip_prefix("BEAGLE_SANDBOX_ID=")
            .map(str::to_owned)
    })
}

struct Ctx {
    id: String,
    repo: PathBuf,
    record_path: PathBuf,
    plan: Plan,
    record: Record,
}

impl Ctx {
    fn load() -> Result<Ctx, String> {
        let id = env_or("BEAGLE_SANDBOX_ID", "");
        if !stack::valid_id(&id) {
            return Err("BEAGLE_SANDBOX_ID is not set to a sandbox id".to_owned());
        }
        if let Some(real) = pid1_id() {
            if real != id {
                return Err(format!(
                    "BEAGLE_SANDBOX_ID is {id}, but this sandbox is {real}"
                ));
            }
        }
        let plan_path = env_or("BEAGLE_SANDBOX_PLAN", "/sandbox/plan.md");
        let text = std::fs::read_to_string(&plan_path)
            .map_err(|e| format!("can't read the plan {plan_path}: {e}"))?;
        let plan = Plan::parse(&text)?;
        let record_path =
            Path::new(&env_or("BEAGLE_SANDBOX_OUT", "/sandbox/out")).join("stack.json");
        let record = match std::fs::read_to_string(&record_path) {
            Ok(t) => Record::parse(&t).map_err(|e| format!("{}: {e}", record_path.display()))?,
            Err(_) => Record::default(),
        };
        if !record.sandbox.is_empty() && record.sandbox != id {
            return Err(format!(
                "{} belongs to sandbox {}, not {id}",
                record_path.display(),
                record.sandbox
            ));
        }
        Ok(Ctx {
            repo: PathBuf::from(env_or("BEAGLE_SANDBOX_REPO", "/work")),
            id,
            record_path,
            plan,
            record,
        })
    }

    fn save(&mut self) -> Result<(), String> {
        self.record.sandbox.clone_from(&self.id);
        self.record.base.clone_from(&self.plan.base);
        let tmp = self.record_path.with_extension("json.tmp");
        std::fs::write(&tmp, self.record.to_json())
            .and_then(|()| std::fs::rename(&tmp, &self.record_path))
            .map_err(|e| format!("can't write {}: {e}", self.record_path.display()))
    }

    /// Runs git in the repo; stdout, trimmed, or what it said on failure.
    fn git(&self, args: &[&str]) -> Result<String, String> {
        run(
            Command::new("git").arg("-C").arg(&self.repo).args(args),
            "git",
            args,
        )
    }

    fn git_ok(&self, args: &[&str]) -> bool {
        self.git(args).is_ok()
    }

    fn gh(&self, args: &[&str]) -> Result<String, String> {
        let mut cmd = Command::new("gh");
        cmd.current_dir(&self.repo).args(args);
        if let Some(r) = &self.plan.repo {
            cmd.args(["--repo", r]);
        }
        run(&mut cmd, "gh", args)
    }

    fn local(&self, b: &str) -> bool {
        self.git_ok(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{b}"),
        ])
    }

    fn remote(&self, b: &str) -> bool {
        self.git_ok(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/remotes/origin/{b}"),
        ])
    }

    fn sha(&self, r: &str) -> Result<String, String> {
        self.git(&["rev-parse", "--verify", &format!("{r}^{{commit}}")])
    }

    /// Where stack entry `i` starts: the previous branch, or the base.
    fn start_point(&self, i: usize) -> Result<String, String> {
        let Some(p) = i.checked_sub(1) else {
            let base = &self.plan.base;
            return Ok(if self.remote(base) {
                format!("origin/{base}")
            } else {
                base.clone()
            });
        };
        let prev = branch(&self.id, &self.plan.entries[p].name);
        if self.local(&prev) {
            Ok(prev)
        } else if self.remote(&prev) {
            Ok(format!("origin/{prev}"))
        } else {
            Err(format!(
                "{prev} doesn't exist yet: run `sbx-pr start {}` first",
                self.plan.entries[p].name
            ))
        }
    }

    fn index(&self, name: &str) -> Result<usize, String> {
        self.plan.index(name).ok_or_else(|| {
            format!(
                "`{name}` is not a ## PRs line of the plan ({})",
                self.plan.names()
            )
        })
    }

    fn start(&mut self, name: &str) -> Result<(), String> {
        let i = self.index(name)?;
        let b = branch(&self.id, name);
        if self.local(&b) {
            self.git(&["checkout", "--quiet", &b])?;
            println!("on {b} (it already existed)");
        } else if self.remote(&b) {
            self.git(&[
                "checkout",
                "--quiet",
                "--no-track",
                "-b",
                &b,
                &format!("origin/{b}"),
            ])?;
            println!("on {b}, from origin");
        } else {
            let from = self.start_point(i)?;
            let sha = self.sha(&from)?;
            self.git(&["checkout", "--quiet", "--no-track", "-b", &b, &from])?;
            self.record.entry(&self.plan, &self.id, name).base_sha = Some(sha);
            println!("on {b}, new from {from}");
        }
        if self
            .record
            .get(name)
            .and_then(|p| p.base_sha.as_ref())
            .is_none()
        {
            let base_sha = self
                .start_point(i)
                .ok()
                .and_then(|from| self.git(&["merge-base", &b, &from]).ok());
            self.record.entry(&self.plan, &self.id, name).base_sha = base_sha;
        }
        self.save()
    }

    fn current(&self) -> Result<String, String> {
        let head = self.git(&["symbolic-ref", "--quiet", "--short", "HEAD"])?;
        head.strip_prefix(&format!("sandbox/{}/", self.id))
            .map(str::to_owned)
            .ok_or_else(|| {
                format!("{head} is not a stack branch; say which: `sbx-pr open NN-slug`")
            })
    }

    fn open(&mut self, name: Option<&str>) -> Result<(), String> {
        let name = match name {
            Some(n) => n.to_owned(),
            None => self.current()?,
        };
        let i = self.index(&name)?;
        let b = branch(&self.id, &name);
        if !self.local(&b) {
            return Err(format!("{b} doesn't exist: `sbx-pr start {name}` first"));
        }
        let base = match i.checked_sub(1) {
            None => self.plan.base.clone(),
            Some(p) => {
                let prev = &self.plan.entries[p].name;
                if self.record.get(prev).and_then(|p| p.number).is_none() {
                    return Err(format!("open {prev} first: this PR is based on it"));
                }
                branch(&self.id, prev)
            }
        };
        let base_ref = if self.remote(&base) {
            format!("origin/{base}")
        } else {
            base.clone()
        };
        let ahead = self.git(&["rev-list", "--count", &format!("{base_ref}..{b}")])?;
        if ahead == "0" {
            return Err(format!("{b} has no commits on top of {base}: commit first"));
        }
        self.git(&[
            "push",
            "--quiet",
            "-u",
            "origin",
            &format!("{b}:refs/heads/{b}"),
        ])
        .map_err(|e| format!("{e}\n(if an earlier branch was rewritten, run `sbx-pr restack`)"))?;
        if self.record.get(&name).and_then(|p| p.number).is_none() {
            let found = self.gh(&[
                "pr", "list", "--head", &b, "--state", "open", "--json", "url", "--jq", ".[0].url",
            ])?;
            let url = if found.is_empty() {
                let body = stack::body(&self.plan, &self.record, &self.id, i);
                let title = self.plan.pr_title(i);
                let out = self.gh(&[
                    "pr", "create", "--draft", "--base", &base, "--head", &b, "--title", &title,
                    "--body", &body,
                ])?;
                out.lines().last().unwrap_or_default().trim().to_owned()
            } else {
                found
            };
            let number = stack::pr_number(&url)
                .ok_or_else(|| format!("gh didn't print a PR URL (got `{url}`)"))?;
            let pr = self.record.entry(&self.plan, &self.id, &name);
            pr.number = Some(number);
            pr.url = Some(url.clone());
            pr.base.clone_from(&base);
            self.save()?;
            println!("opened draft #{number} {url} (base {base})");
        } else {
            println!("pushed {b}; its draft PR is already open");
        }
        self.update_bodies()
    }

    /// Rewrites the stack table in every opened PR.
    fn update_bodies(&self) -> Result<(), String> {
        let mut failed = Vec::new();
        for (i, e) in self.plan.entries.iter().enumerate() {
            let Some(n) = self.record.get(&e.name).and_then(|p| p.number) else {
                continue;
            };
            let body = stack::body(&self.plan, &self.record, &self.id, i);
            if let Err(err) = self.gh(&["pr", "edit", &n.to_string(), "--body", &body]) {
                failed.push(format!("#{n}: {err}"));
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "couldn't update the stack table in {}",
                failed.join("; ")
            ))
        }
    }

    fn status(&self) -> String {
        let mut out = format!("base {}\n", self.plan.base);
        for e in &self.plan.entries {
            let b = branch(&self.id, &e.name);
            let pr = self.record.get(&e.name);
            let state = match pr.and_then(|p| Some((p.number?, p.url.as_deref()?))) {
                Some((n, url)) => format!("draft #{n} {url}"),
                None if self.local(&b) => "started, not opened".to_owned(),
                None => "not started".to_owned(),
            };
            let _ = writeln!(out, "{b}: {state}");
        }
        out
    }
}

/// Runs `cmd`; its stdout trimmed, or an error with what it said.
fn run(cmd: &mut Command, name: &str, args: &[&str]) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("can't run {name}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        let shown: Vec<&str> = args.iter().take(4).copied().collect();
        Err(format!(
            "`{name} {}` failed: {}",
            shown.join(" "),
            said.trim()
        ))
    }
}
