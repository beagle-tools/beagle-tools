//! `close`: take a PR's review out of the queue without going through it,
//! e.g. a cleanup script closing reviews of PRs that merged or that others
//! approved. The PR shows as `dismissed`, with the reason and when, until
//! it is queued again; a job not yet claimed is ended so no reviewer
//! picks it up.

use tandem_cache::{Cache, Dismissals, ReviewQueue};
use tandem_core::{Result, TandemError};

use crate::pr_ref::PrRef;
use crate::state::{self, Stage};

/// What the reviewer's job records when `close` ends it before a claim.
pub const CLOSED_BEFORE_CLAIM: &str = "closed from the queue before a review";

/// What `close` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// It was waiting (or reviewing, or failed) and is closed now.
    Now,
    /// It was already closed; nothing changed.
    Already,
}

/// Closes `pr`'s review with an optional `reason`. A PR that was never
/// queued is an error.
pub fn close(cache: &Cache, pr: &PrRef, reason: Option<&str>) -> Result<Closed> {
    let slug = pr.repo.slug();
    let Some(row) = state::rows(cache)?
        .into_iter()
        .find(|r| r.pr.repo.slug() == slug && r.pr.number == pr.number)
    else {
        return Err(TandemError::Config(format!(
            "{} is not in the review queue",
            pr.label()
        )));
    };
    if row.dismissed_at.is_some() {
        return Ok(Closed::Already);
    }
    if row.stage == Stage::Queued {
        // Still pending: end the job so a reviewer never claims it.
        let pending = cache
            .pending_review_jobs()?
            .into_iter()
            .filter(|j| j.repo == slug && j.number == pr.number);
        for job in pending {
            cache.finish_review_job(&job.id, None, Some(CLOSED_BEFORE_CLAIM))?;
        }
    }
    cache.dismiss(&slug, pr.number, reason)?;
    Ok(Closed::Now)
}

#[cfg(test)]
#[path = "close_tests.rs"]
mod tests;
