//! Merged-PR archive: when a PR merges, its cached data (detail, diff,
//! comments, agent runs) is kept for three days, then purged at
//! 11:59:59 PM US Eastern time (EST or EDT) on the third day.

use chrono::{
    DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveTime, Offset, TimeZone, Utc, Weekday,
};
use rusqlite::params;
use tandem_core::github::{ArchivedPr, PullRequest, RepoRef};
use tandem_core::{Result, TandemError};

use crate::schema::cache_err;
use crate::Cache;

/// US Eastern time's offset on `date` at end of day: EDT (UTC-4) from the
/// second Sunday of March to the day before the first Sunday of November,
/// EST (UTC-5) otherwise. The switch happens at 2 AM, so 11:59:59 PM on a
/// switch day already has the new offset.
fn eastern(date: NaiveDate) -> FixedOffset {
    let nth_sunday = |month: u32, n: u8| {
        NaiveDate::from_weekday_of_month_opt(date.year(), month, Weekday::Sun, n)
    };
    // Both Sundays exist in every year, so the `false` fallback can't fire.
    let dst = nth_sunday(3, 2)
        .zip(nth_sunday(11, 1))
        .is_some_and(|(start, end)| date >= start && date < end);
    let hours = if dst { 4 } else { 5 };
    // -4h/-5h are always valid offsets; the UTC fallback can't fire.
    FixedOffset::west_opt(hours * 3600).unwrap_or(Utc.fix())
}

/// Purge deadline: 11:59:59 PM US Eastern (EST or EDT, whichever is in
/// effect that day) on the third day after archival.
pub fn purge_deadline(archived_at: DateTime<Utc>) -> DateTime<Utc> {
    // The archival's Eastern calendar date (the offset is taken from the
    // UTC date; it can only differ within an hour of a switch night).
    let day = archived_at
        .with_timezone(&eastern(archived_at.date_naive()))
        .date_naive();
    let eod = NaiveTime::from_hms_opt(23, 59, 59).unwrap_or(NaiveTime::MIN);
    let deadline_day = day + Duration::days(3);
    // Fixed offsets never produce ambiguous local times, so the fallback
    // can't fire.
    eastern(deadline_day)
        .from_local_datetime(&deadline_day.and_time(eod))
        .single()
        .map_or(archived_at + Duration::days(3), |dt| dt.with_timezone(&Utc))
}

/// What `purge_expired` deleted from the DB, for the caller to mirror
/// on disk: agent-run log directories (by their log file's path) and
/// the (repo, PR number) pairs whose on-disk agent checkout
/// (`ensure_pr_checkout`'s clone) should be removed too.
#[derive(Debug, Default)]
pub struct PurgedRuns {
    /// `log_path` of every deleted run; the run dir is its parent.
    pub log_paths: Vec<String>,
    /// `(repo slug, PR number)` of every purged PR.
    pub repos: Vec<(String, u64)>,
}

/// Every table keyed by a single PR. Used both by the retention sweep
/// and by `forget_pr`, so neither can drift and leave rows behind.
const PR_SCOPED_DELETES: &[&str] = &[
    "DELETE FROM pull_requests WHERE repo = ?1 AND number = ?2",
    "DELETE FROM pr_details WHERE repo = ?1 AND number = ?2",
    "DELETE FROM diffs WHERE repo = ?1 AND number = ?2",
    // Before local_comments: the subquery needs those rows to exist.
    "DELETE FROM comment_revisions WHERE comment_id IN
       (SELECT id FROM local_comments WHERE repo = ?1 AND pr_number = ?2)",
    "DELETE FROM local_comments WHERE repo = ?1 AND pr_number = ?2",
    "DELETE FROM agent_runs WHERE repo = ?1 AND pr_number = ?2",
    "DELETE FROM pr_summaries WHERE repo = ?1 AND number = ?2",
    "DELETE FROM archived_prs WHERE repo = ?1 AND number = ?2",
];

/// Log paths of the runs belonging to one PR, so the caller can delete
/// their directories off disk after the rows are gone.
fn run_log_paths(conn: &rusqlite::Connection, repo: &str, number: u64) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare("SELECT json FROM agent_runs WHERE repo = ?1 AND pr_number = ?2")
        .map_err(cache_err)?;
    let rows = stmt
        .query_map(params![repo, number], |row| row.get::<_, String>(0))
        .map_err(cache_err)?;
    let mut paths = Vec::new();
    for row in rows {
        let run: tandem_core::agent::AgentRun = serde_json::from_str(&row.map_err(cache_err)?)?;
        paths.push(run.log_path);
    }
    Ok(paths)
}

/// Retention of merged PRs: archive on merge, purge after the deadline.
pub trait ArchiveStore {
    /// Record a merged PR in the archive (no-op if already archived).
    fn archive_pr(&self, pr: &PullRequest, now: DateTime<Utc>) -> Result<()>;
    /// Archived PRs for a repo, most recently archived first.
    fn list_archived(&self, repo: &RepoRef) -> Result<Vec<ArchivedPr>>;
    /// Delete every trace of archive entries whose deadline has passed.
    fn purge_expired(&mut self, now: DateTime<Utc>) -> Result<PurgedRuns>;
    /// Delete everything cached for one PR right now, without waiting
    /// for the retention window — "I'm done with this one, forget it".
    fn forget_pr(&mut self, repo: &RepoRef, number: u64) -> Result<PurgedRuns>;
}

impl ArchiveStore for Cache {
    fn archive_pr(&self, pr: &PullRequest, now: DateTime<Utc>) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO archived_prs (repo, number, archived_at, purge_after, json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    pr.repo.slug(),
                    pr.number,
                    now.to_rfc3339(),
                    purge_deadline(now).to_rfc3339(),
                    serde_json::to_string(pr)?
                ],
            )
            .map_err(cache_err)?;
        Ok(())
    }

    fn list_archived(&self, repo: &RepoRef) -> Result<Vec<ArchivedPr>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT json, archived_at, purge_after FROM archived_prs
                 WHERE repo = ?1 ORDER BY archived_at DESC",
            )
            .map_err(cache_err)?;
        let rows = stmt
            .query_map(params![repo.slug()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(cache_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (json, archived_at, purge_after) = row.map_err(cache_err)?;
            out.push(ArchivedPr {
                pull_request: serde_json::from_str(&json)?,
                archived_at: parse_ts(&archived_at)?,
                purge_after: parse_ts(&purge_after)?,
            });
        }
        Ok(out)
    }

    fn purge_expired(&mut self, now: DateTime<Utc>) -> Result<PurgedRuns> {
        let expired: Vec<(String, u64)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT repo, number FROM archived_prs WHERE purge_after < ?1")
                .map_err(cache_err)?;
            let rows = stmt
                .query_map(params![now.to_rfc3339()], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
                })
                .map_err(cache_err)?;
            rows.collect::<std::result::Result<_, _>>()
                .map_err(cache_err)?
        };

        let mut log_paths = Vec::new();
        for (repo, number) in &expired {
            log_paths.extend(run_log_paths(&self.conn, repo, *number)?);
        }

        let tx = self.conn.transaction().map_err(cache_err)?;
        for (repo, number) in &expired {
            for sql in PR_SCOPED_DELETES {
                tx.execute(sql, params![repo, number]).map_err(cache_err)?;
            }
            tracing::info!(repo, number, "purged archived PR data");
        }
        tx.commit().map_err(cache_err)?;
        Ok(PurgedRuns {
            log_paths,
            repos: expired,
        })
    }

    fn forget_pr(&mut self, repo: &RepoRef, number: u64) -> Result<PurgedRuns> {
        let slug = repo.slug();
        let log_paths = run_log_paths(&self.conn, &slug, number)?;
        let tx = self.conn.transaction().map_err(cache_err)?;
        for sql in PR_SCOPED_DELETES {
            tx.execute(sql, params![slug, number]).map_err(cache_err)?;
        }
        tx.commit().map_err(cache_err)?;
        tracing::info!(repo = %slug, number, "forgot PR data");
        Ok(PurgedRuns {
            log_paths,
            repos: vec![(slug, number)],
        })
    }
}

pub(crate) fn parse_ts(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| TandemError::Cache(format!("bad timestamp in archive: {e}")))
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
