//! Reviews closed from the review TUI's queue without being gone through
//! (`beagle tandem close`): a cleanup script, or you, saying a PR no longer
//! needs your review. One row per PR, with when and why.

use chrono::{DateTime, Utc};
use rusqlite::params;
use tandem_core::Result;

use crate::archive::parse_ts;
use crate::schema::cache_err;
use crate::Cache;

/// One closed review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dismissal {
    /// `owner/name` slug.
    pub repo: String,
    /// PR number.
    pub number: u64,
    /// When it was closed.
    pub dismissed_at: DateTime<Utc>,
    /// Why, if a reason was given.
    pub reason: Option<String>,
}

/// Closing reviews in the review TUI's queue.
pub trait Dismissals {
    /// Record that a PR's review was closed now, replacing any earlier
    /// record for it.
    fn dismiss(&self, repo: &str, number: u64, reason: Option<&str>) -> Result<()>;
    /// Every closed review, in no particular order. A store opened
    /// read-only before this table existed has none.
    fn list_dismissals(&self) -> Result<Vec<Dismissal>>;
}

impl Dismissals for Cache {
    fn dismiss(&self, repo: &str, number: u64, reason: Option<&str>) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO pr_dismissals (repo, number, dismissed_at, reason) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(repo, number) DO UPDATE SET
                   dismissed_at = excluded.dismissed_at, reason = excluded.reason",
                params![repo, number, Utc::now().to_rfc3339(), reason],
            )
            .map_err(cache_err)?;
        Ok(())
    }

    fn list_dismissals(&self) -> Result<Vec<Dismissal>> {
        let stmt = self
            .conn
            .prepare("SELECT repo, number, dismissed_at, reason FROM pr_dismissals");
        let mut stmt = match stmt {
            Ok(stmt) => stmt,
            // `beagle serve` reads the store read-only and never migrates
            // it: an older store just has nothing closed yet.
            Err(e) if e.to_string().contains("no such table") => return Ok(Vec::new()),
            Err(e) => return Err(cache_err(e)),
        };
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, u64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(cache_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (repo, number, dismissed_at, reason) = row.map_err(cache_err)?;
            out.push(Dismissal {
                repo,
                number,
                dismissed_at: parse_ts(&dismissed_at)?,
                reason,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
// Tests fail loudly on a broken fixture rather than threading Results.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_dismissal_is_recorded_and_replaced() {
        let cache = Cache::open_in_memory().unwrap();
        assert_eq!(cache.list_dismissals().unwrap(), Vec::new());
        cache.dismiss("o/r", 1, Some("merged")).unwrap();
        cache.dismiss("o/r", 1, None).unwrap();
        let all = cache.list_dismissals().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].repo.as_str(), all[0].number), ("o/r", 1));
        assert_eq!(all[0].reason, None);
    }

    #[test]
    fn a_store_from_before_the_table_has_no_dismissals() {
        let dir = std::env::temp_dir().join(format!("tandem-dismiss-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.sqlite3");
        let _ = std::fs::remove_file(&path);
        rusqlite::Connection::open(&path).unwrap();
        let cache = Cache::open_read_only(&path).unwrap();
        assert_eq!(cache.list_dismissals().unwrap(), Vec::new());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
