//! The plan's `## Budget` and the runner's tally against it.
//!
//! ```text
//! ## Budget "2h, 15 iterations, $10" ──Limits::parse──▶ Limits
//!                                                          │
//! claude -p stream-json ──stream::parse_line──▶ Tracker::observe
//!                     (after each iteration) ──▶ Tracker::check(elapsed)
//!                                                  ──▶ None | Budget | Timeout | BlockedAuth
//! ```
//!
//! Matt's agent signs in with a subscription token, so nothing is billed
//! per token: `total_cost_usd` is Claude Code's estimate at API prices.
//! The budget therefore caps three things, any one of which stops the run:
//! iterations (`budget`), the estimated spend (`budget`) and wall-clock
//! time (`timeout`).

use std::time::Duration;

use crate::stop::StopReason;
use crate::stream::{self, Event, Service};

/// Wall clock when the plan doesn't say.
pub const DEFAULT_WALL_CLOCK: Duration = Duration::from_hours(4);
/// Iterations when the plan doesn't say.
pub const DEFAULT_ITERATIONS: u32 = 30;
/// Estimated USD when the plan doesn't say.
pub const DEFAULT_USD: f64 = 20.0;
/// Rounds in a row without progress before `no_progress`, when the plan
/// doesn't say.
pub const DEFAULT_NO_PROGRESS: u32 = 3;

/// What a run may use. Memory and CPUs are passed to podman as written.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Wall-clock time from the first iteration.
    pub wall_clock: Duration,
    /// `claude -p` iterations (rounds).
    pub iterations: u32,
    /// Estimated spend, summed from each iteration's `total_cost_usd`.
    pub usd: f64,
    /// Container memory (`4g`), `None` for the default.
    pub memory: Option<String>,
    /// Container CPUs, `None` for the default.
    pub cpus: Option<u32>,
    /// Rounds in a row with no new commit, scout change or new `out/`
    /// file before the run stops as `no_progress`.
    pub no_progress: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            wall_clock: DEFAULT_WALL_CLOCK,
            iterations: DEFAULT_ITERATIONS,
            usd: DEFAULT_USD,
            memory: None,
            cpus: None,
            no_progress: DEFAULT_NO_PROGRESS,
        }
    }
}

impl Limits {
    /// Reads a `## Budget` body: comma-, semicolon- or line-separated
    /// clauses, in any order, each one of `2h` / `90m` / `1h30m` (optionally
    /// "wall clock"), `15 iterations` (or rounds), `$10` (or `10 usd`),
    /// `4g memory`, `4 CPUs`, `3 rounds without progress`. Anything left out keeps its default, and a
    /// clause that mentions "default" is skipped. A trailing `(…)` note is
    /// ignored.
    ///
    /// # Errors
    /// The clause it can't read, or a limit that is zero.
    pub fn parse(body: &str) -> Result<Self, String> {
        let mut limits = Self::default();
        let clauses = body
            .lines()
            .map(|l| l.trim().trim_start_matches(['-', '*']).trim())
            .flat_map(|l| l.split([',', ';']))
            .map(|c| strip_note(c).trim().trim_end_matches('.').trim())
            .filter(|c| !c.is_empty());
        for clause in clauses {
            limits.apply(clause)?;
        }
        Ok(limits)
    }

    fn apply(&mut self, clause: &str) -> Result<(), String> {
        let lower = clause.to_ascii_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        let bad = || {
            format!("can't read `{clause}`; write e.g. `4h, 30 iterations, $20, 4g memory, 4 CPUs`")
        };
        if lower.contains("default") {
            return Ok(());
        }
        if lower.contains("progress") {
            let n: u32 = words.iter().find_map(|w| w.parse().ok()).ok_or_else(bad)?;
            if n == 0 {
                return Err(format!("`{clause}`: at least 1 round without progress"));
            }
            self.no_progress = n;
        } else if let Some(usd) = usd(&words) {
            if usd <= 0.0 {
                return Err(format!("`{clause}`: the spend must be more than $0"));
            }
            self.usd = usd;
        } else if words
            .iter()
            .any(|w| w.starts_with("iteration") || w.starts_with("round"))
        {
            let n: u32 = words.first().and_then(|w| w.parse().ok()).ok_or_else(bad)?;
            if n == 0 {
                return Err(format!("`{clause}`: at least 1 iteration"));
            }
            self.iterations = n;
        } else if words.iter().any(|w| w.starts_with("cpu")) {
            let n: u32 = words.first().and_then(|w| w.parse().ok()).ok_or_else(bad)?;
            self.cpus = Some(n).filter(|n| *n > 0);
        } else if words.contains(&"memory") || words.contains(&"ram") {
            let size = words.iter().find(|w| is_size(w)).ok_or_else(bad)?;
            self.memory = Some((*size).to_owned());
        } else {
            let first = words.first().ok_or_else(bad)?;
            let wall = duration(first).ok_or_else(bad)?;
            let rest = words[1..].join(" ");
            if !(rest.is_empty() || rest == "wall clock" || rest == "wall-clock") {
                return Err(bad());
            }
            if wall.is_zero() {
                return Err(format!("`{clause}`: the wall clock must be more than 0"));
            }
            self.wall_clock = wall;
        }
        Ok(())
    }
}

/// `clause` without a trailing parenthesised note.
fn strip_note(clause: &str) -> &str {
    clause.find('(').map_or(clause, |i| &clause[..i])
}

/// `$10`, `$2.50`, `10 usd`, `10 dollars`.
fn usd(words: &[&str]) -> Option<f64> {
    if let Some(n) = words.iter().find_map(|w| w.strip_prefix('$')) {
        return n.parse().ok();
    }
    match words {
        [n, unit, ..] if matches!(*unit, "usd" | "dollars") => n.parse().ok(),
        _ => None,
    }
}

/// `4g`, `512m`, `8gb`.
fn is_size(word: &str) -> bool {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = &word[digits.len()..];
    !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
        && matches!(unit, "g" | "gb" | "m" | "mb")
}

/// `2h`, `90m`, `1h30m`, `45s`.
fn duration(word: &str) -> Option<Duration> {
    let mut total = 0u64;
    let mut number = String::new();
    let mut any = false;
    for c in word.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let n: u64 = number.parse().ok()?;
        number.clear();
        total += n * match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        any = true;
    }
    (any && number.is_empty()).then(|| Duration::from_secs(total))
}

/// The run's usage so far against its [`Limits`]. Survives a resume by
/// being rebuilt from `state.json` with [`Tracker::resume`].
#[derive(Debug, Clone, PartialEq)]
pub struct Tracker {
    limits: Limits,
    /// Iterations finished (a `result` line seen).
    pub iterations: u32,
    /// `num_turns` summed over iterations.
    pub turns: u64,
    /// `total_cost_usd` summed over iterations.
    pub cost_usd: f64,
    /// Why a credential stopped working, once the stream says so:
    /// Claude's own, or one a failed tool call shows.
    pub auth_failure: Option<String>,
    /// Whose credential that was.
    pub auth_service: Option<Service>,
}

impl Tracker {
    /// A fresh run.
    #[must_use]
    pub fn new(limits: Limits) -> Self {
        Self::resume(limits, 0, 0, 0.0)
    }

    /// A resumed run that already used this much.
    #[must_use]
    pub fn resume(limits: Limits, iterations: u32, turns: u64, cost_usd: f64) -> Self {
        Self {
            limits,
            iterations,
            turns,
            cost_usd,
            auth_failure: None,
            auth_service: None,
        }
    }

    /// Feeds one stream-json line; returns what it was.
    pub fn observe(&mut self, line: &str) -> Event {
        let event = stream::parse_line(line);
        match &event {
            Event::Result(usage) => {
                self.iterations += 1;
                self.turns += usage.turns;
                self.cost_usd += usage.cost_usd;
            }
            Event::AuthFailed(why) => self.auth_failed(Service::Claude, why),
            Event::ToolAuthFailed(service, why) => self.auth_failed(*service, why),
            Event::Other => {}
        }
        event
    }

    fn auth_failed(&mut self, service: Service, why: &str) {
        if self.auth_failure.is_none() {
            self.auth_failure = Some(why.to_owned());
            self.auth_service = Some(service);
        }
    }

    /// Feeds a whole iteration's output.
    pub fn observe_all(&mut self, output: &str) {
        for line in output.lines() {
            self.observe(line);
        }
    }

    /// Why the run must stop now, `elapsed` since it started, or `None` to
    /// go on. Auth comes first (nothing else can work), then spend and
    /// iterations (`budget`), then wall clock (`timeout`). "Exceeded" means
    /// reached: a run with 30 iterations allowed stops after the 30th.
    #[must_use]
    pub fn check(&self, elapsed: Duration) -> Option<StopReason> {
        if self.auth_failure.is_some() {
            Some(StopReason::BlockedAuth)
        } else if self.cost_usd >= self.limits.usd || self.iterations >= self.limits.iterations {
            Some(StopReason::Budget)
        } else if elapsed >= self.limits.wall_clock {
            Some(StopReason::Timeout)
        } else {
            None
        }
    }

    /// The limits being enforced.
    #[must_use]
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Estimated USD left, never below 0 (for the iteration prompt).
    #[must_use]
    pub fn usd_left(&self) -> f64 {
        (self.limits.usd - self.cost_usd).max(0.0)
    }
}

#[cfg(test)]
mod tests;
