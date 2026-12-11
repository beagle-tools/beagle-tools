//! The fake `git` in `/work` for the loop tests: what it reports, and
//! the exits of a push or a fetch.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use std::cell::RefCell;
use std::rc::Rc;

/// The repo in `/work`, for the fake's `git`.
pub(super) struct FakeGit {
    pub(super) branch: String,
    pub(super) dirty: String,
    pub(super) commits: String,
    /// `git rev-parse HEAD --all`; a round may change it.
    pub(super) refs: Rc<RefCell<String>>,
    pub(super) push_code: i32,
    /// Every `git` fails, as when the container is gone.
    pub(super) broken: bool,
    /// The exit of `git fetch … origin …`.
    pub(super) fetch_code: i32,
    /// `origin/<branch>` is `HEAD` (until a commit moves `HEAD`).
    pub(super) on_origin: bool,
}

impl Default for FakeGit {
    fn default() -> Self {
        Self {
            branch: "main".to_owned(),
            dirty: String::new(),
            commits: String::new(),
            refs: Rc::new(RefCell::new("aaaa\n".to_owned())),
            push_code: 0,
            broken: false,
            fetch_code: 0,
            on_origin: false,
        }
    }
}

impl FakeGit {
    /// `(exit, stdout)` for `git <args>`.
    pub(super) fn answer(&mut self, args: &[String]) -> (i32, String) {
        if self.broken && args.first().is_none_or(|a| a != "clone") {
            return (125, String::new());
        }
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let words: &[&str] = match words.as_slice() {
            ["-c", _, "-c", _, rest @ ..] => rest,
            all => all,
        };
        match words {
            ["rev-parse", "--abbrev-ref", "HEAD"] => (0, format!("{}\n", self.branch)),
            ["rev-parse", "--short", "HEAD"] => (0, "1234abc\n".to_owned()),
            ["rev-parse", "HEAD", "--all"] => (0, self.refs.borrow().clone()),
            ["rev-parse", "HEAD", tracking] if tracking.starts_with("refs/remotes/origin/") => {
                if self.on_origin {
                    (0, "1234abc\n1234abc\n".to_owned())
                } else {
                    (128, "1234abc\n".to_owned())
                }
            }
            ["status", ..] => (0, self.dirty.clone()),
            ["log", ..] => (0, self.commits.clone()),
            ["commit", ..] => {
                self.dirty.clear();
                self.on_origin = false;
                self.commits.push_str("5678def WIP\n");
                (0, String::new())
            }
            ["push", ..] => (self.push_code, String::new()),
            ["fetch", "--quiet", "origin", ..] => (self.fetch_code, String::new()),
            ["bundle", "create", ..] => (i32::from(self.commits.is_empty()) * 128, String::new()),
            _ => (0, String::new()),
        }
    }
}
