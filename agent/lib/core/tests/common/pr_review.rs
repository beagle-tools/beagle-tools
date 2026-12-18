//! The `examples/pr-review` rig: a fake `beagle` (Tandem's queue and
//! `agent run`), a fake `gh` that answers the facts query from `~/pr.json`
//! (or `~/pr-<n>.json`) and records approvals, and [`Pr`], the GraphQL
//! answer that fake serves.

use serde_json::{json, Value};

use super::{Outcome, Rig};

/// The head commit every [`Pr`] starts on.
pub const HEAD: &str = "1111111111111111111111111111111111111111";
/// An older commit.
pub const OLD: &str = "0000000000000000000000000000000000000000";

/// One review: author, is a bot, state, commit.
pub type Review = (&'static str, bool, &'static str, &'static str);

/// One review thread.
#[derive(Debug, Clone)]
pub struct Thread {
    pub resolved: bool,
    pub outdated: bool,
    pub path: &'static str,
    pub author: &'static str,
    pub bot: bool,
    pub body: &'static str,
}

/// The facts query's answer for one PR, built from plain fields.
#[derive(Debug, Clone)]
pub struct Pr {
    pub viewer: &'static str,
    pub number: u64,
    pub state: &'static str,
    pub draft: bool,
    pub own: bool,
    pub head: &'static str,
    pub base: &'static str,
    /// The open PR the base branch comes from.
    pub stacked_on: Option<u64>,
    pub mergeable: &'static str,
    pub reviews: Vec<Review>,
    pub threads: Vec<Thread>,
    pub files: Vec<&'static str>,
    /// `(name, conclusion)`; a conclusion of `""` is still running.
    pub checks: Vec<(&'static str, &'static str)>,
}

impl Default for Pr {
    fn default() -> Self {
        Self {
            viewer: "me",
            number: 12,
            state: "OPEN",
            draft: false,
            own: false,
            head: HEAD,
            base: "main",
            stacked_on: None,
            mergeable: "MERGEABLE",
            reviews: Vec::new(),
            threads: Vec::new(),
            files: vec!["src/lib.rs"],
            checks: vec![("build", "SUCCESS")],
        }
    }
}

fn author(login: &str, bot: bool) -> Value {
    json!({"__typename": if bot { "Bot" } else { "User" }, "login": login})
}

impl Pr {
    pub fn json(&self) -> Value {
        let reviews: Vec<Value> = self
            .reviews
            .iter()
            .map(|(who, bot, state, oid)| {
                json!({"state": state, "author": author(who, *bot), "commit": {"oid": oid}})
            })
            .collect();
        let threads: Vec<Value> = self
            .threads
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({
                    "isResolved": t.resolved, "isOutdated": t.outdated,
                    "path": t.path, "line": if t.outdated { Value::Null } else { json!(i + 1) },
                    "originalLine": i + 1,
                    "comments": {"nodes": [{
                        "author": author(t.author, t.bot), "body": t.body,
                        "url": format!("https://github.com/acme/widgets/pull/{}#discussion_r{i}", self.number),
                    }]},
                })
            })
            .collect();
        let checks: Vec<Value> = self
            .checks
            .iter()
            .map(|(name, conclusion)| {
                let (conclusion, status) = if conclusion.is_empty() {
                    (Value::Null, "IN_PROGRESS")
                } else {
                    (json!(conclusion), "COMPLETED")
                };
                json!({"__typename": "CheckRun", "name": name, "conclusion": conclusion, "status": status})
            })
            .collect();
        let rollup = if self.checks.iter().any(|(_, c)| *c == "FAILURE") {
            "FAILURE"
        } else {
            "SUCCESS"
        };
        let stacked: Vec<Value> = self
            .stacked_on
            .iter()
            .map(|n| json!({"number": n}))
            .collect();
        json!({"data": {
            "viewer": {"login": self.viewer},
            "repository": {
                "nameWithOwner": "acme/widgets",
                "defaultBranchRef": {"name": "main"},
                "pullRequest": {
                    "number": self.number, "state": self.state, "isDraft": self.draft,
                    "mergeable": self.mergeable, "mergeStateStatus": "CLEAN",
                    "headRefOid": self.head, "baseRefName": self.base,
                    "viewerDidAuthor": self.own,
                    "author": author(if self.own { self.viewer } else { "bob" }, false),
                    "baseRef": {"associatedPullRequests": {"nodes": stacked}},
                    "reviews": {"nodes": reviews},
                    "reviewThreads": {"nodes": threads},
                    "files": {"nodes": self.files.iter().map(|p| json!({"path": p})).collect::<Vec<_>>()},
                    "commits": {"nodes": [{"commit": {"statusCheckRollup": {
                        "state": rollup, "contexts": {"nodes": checks},
                    }}}]},
                },
            },
        }})
    }

    /// Serves this PR to the fake `gh` for every number.
    pub fn serve(&self, rig: &Rig) {
        std::fs::write(rig.path().join("pr.json"), self.json().to_string()).unwrap();
    }

    /// Serves this PR to the fake `gh` for its own number only.
    pub fn serve_as_number(&self, rig: &Rig) {
        let file = rig.path().join(format!("pr-{}.json", self.number));
        std::fs::write(file, self.json().to_string()).unwrap();
    }
}

/// The fake `beagle`. The queue is `~/queue`, one `owner/repo#n` per line,
/// oldest first; a line `! owner/repo#n` cannot be fetched. `tandem add`
/// appends to it and to `~/add.log`; `tandem claim` pops it the way the
/// real one does; `tandem fail` and `agent run` are recorded in
/// `~/fail.log` and `~/ctl.log` (`agent run` exits `$RUN_EXIT`).
pub const FAKE_BEAGLE: &str = r#"#!/bin/sh
q="$HOME/queue"
case "$1 $2" in
    "tandem add") shift 2; echo "$*" >> "$HOME/add.log"; echo "$1" >> "$q" ;;
    "tandem claim")
        out=$4
        while [ -s "$q" ]; do
            pr=$(head -n 1 "$q")
            tail -n +2 "$q" > "$q.new"; mv "$q.new" "$q"
            case "$pr" in
                "! "*) echo "could not fetch ${pr#! }: not found" >&2; continue ;;
            esac
            n=$(( $(cat "$HOME/claims" 2>/dev/null || echo 0) + 1 ))
            echo "$n" > "$HOME/claims"
            mkdir -p "$out"
            echo "run-$n $out/context.md"
            echo "claimed $pr" >&2
            exit 0
        done ;;
    "tandem fail") shift 2; echo "$*" >> "$HOME/fail.log" ;;
    "agent run") shift 2; echo "$*" >> "$HOME/ctl.log"; exit "${RUN_EXIT:-0}" ;;
    *) exit 2 ;;
esac
"#;

/// The fake `gh`: the facts query prints `~/pr-<n>.json` or `~/pr.json`
/// (exits 1 when `$GH_DOWN` is set); a POST is recorded in `~/post.log`,
/// one argument per line, and answers `{"id":1}`.
pub const FAKE_GH: &str = r#"#!/bin/sh
[ -z "${GH_DOWN:-}" ] || { echo "gh: HTTP 401: Bad credentials" >&2; exit 1; }
case "$1 $2" in
    "api graphql")
        n=""
        for arg in "$@"; do case "$arg" in number=*) n=${arg#number=} ;; esac; done
        if [ -f "$HOME/pr-$n.json" ]; then cat "$HOME/pr-$n.json"; else cat "$HOME/pr.json"; fi ;;
    "api -X")
        printf '%s\n' "$@" >> "$HOME/post.log"
        echo '{"id":1}' ;;
    *) exit 2 ;;
esac
"#;

/// A rig with only the fakes on PATH, plus the system tools the scripts
/// use, serving an open, clean [`Pr`].
pub fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.isolate(&[
        "sh", "grep", "sed", "tail", "head", "cat", "mkdir", "mv", "cp", "jq", "awk", "tr",
        "dirname", "basename",
    ]);
    rig.fake("beagle", FAKE_BEAGLE);
    rig.fake("gh", FAKE_GH);
    Pr::default().serve(&rig);
    rig
}

pub fn queue(rig: &Rig, prs: &[&str]) {
    let mut body = prs.join("\n");
    body.push('\n');
    std::fs::write(rig.path().join("queue"), body).unwrap();
}

pub fn log(rig: &Rig, name: &str) -> Option<String> {
    std::fs::read_to_string(rig.path().join(name)).ok()
}

pub fn gate(rig: &mut Rig) -> Outcome {
    rig.run_in("pr-review", "pr-review-gate.sh", "pr-review")
}

/// Runs pr-approve for acme/widgets#12 on `decision`, as the reviewer
/// would start it.
pub fn approve(rig: &mut Rig, decision: &Value) -> Outcome {
    let parent = rig.path().join("reviewer");
    std::fs::create_dir_all(&parent).unwrap();
    std::fs::write(parent.join("decision.json"), decision.to_string()).unwrap();
    rig.set("AGENTD_PARENT_DATA_DIR", parent.display().to_string());
    rig.set("AGENTD_PARAM_PR", "acme/widgets#12");
    rig.run_in("pr-review", "pr-approve.sh", "pr-approve")
}

/// A decision to approve [`HEAD`] with nothing to say.
pub fn lgtm() -> Value {
    json!({
        "action": "approve", "pr": "acme/widgets#12", "head_sha": HEAD, "notes": [],
        "summary": "small, tested change", "risky": false, "ci": "all passing",
        "conflicts": "none",
    })
}
