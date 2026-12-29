//! Seen news deduplication and report stream state repository matching `src/db/news.ts`.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, OptionalExtension, Row};
use sr_core::domain::{NewsCategory, NewsReportState, NewsStreamKey};
use sr_core::news_dedup::SEEN_NEWS_RETENTION_DAYS;

use crate::database::Database;
use crate::error::{format_iso_ms, parse_row_enum, DbResult};

const HAS_SEEN_SQL: &str = "SELECT 1 FROM seen_news_items WHERE item_key = ?1";

const INSERT_SEEN_SQL: &str =
    "INSERT OR IGNORE INTO seen_news_items (item_key, category, published_at, seen_at)
     VALUES (?1, ?2, ?3, ?4)";

const PRUNE_OLD_SQL: &str = "DELETE FROM seen_news_items WHERE seen_at < ?1";

const GET_REPORT_STATE_SQL: &str = "SELECT guild_id, stream_key, last_checked_at, last_reported_at
     FROM news_report_state
     WHERE guild_id = ?1 AND stream_key = ?2";

const UPSERT_REPORT_STATE_SQL: &str =
    "INSERT INTO news_report_state (guild_id, stream_key, last_checked_at, last_reported_at)
     VALUES (?1, ?2, ?3, ?4)
     ON CONFLICT(guild_id, stream_key) DO UPDATE SET
       last_checked_at = excluded.last_checked_at,
       last_reported_at = COALESCE(excluded.last_reported_at, news_report_state.last_reported_at)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenNewsEntry {
    pub item_keys: Vec<String>,
    pub category: NewsCategory,
    pub published_at: String,
}

fn map_report_state_row(row: &Row<'_>) -> rusqlite::Result<NewsReportState> {
    let stream_raw: String = row.get(1)?;
    Ok(NewsReportState {
        guild_id: row.get(0)?,
        stream_key: parse_row_enum(1, stream_raw)?,
        last_checked_at: row.get(2)?,
        last_reported_at: row.get(3)?,
    })
}

#[derive(Clone)]
pub struct NewsRepository {
    db: Database,
}

impl NewsRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn get_report_state(
        &self,
        guild_id: &str,
        stream_key: NewsStreamKey,
    ) -> DbResult<Option<NewsReportState>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(GET_REPORT_STATE_SQL)?;
        Ok(stmt
            .query_row(params![guild_id, stream_key.as_str()], map_report_state_row)
            .optional()?)
    }

    pub fn record_report_run(
        &self,
        guild_id: &str,
        stream_key: NewsStreamKey,
        now: DateTime<Utc>,
        sent: bool,
    ) -> DbResult<()> {
        let now_iso = format_iso_ms(now);
        let reported_at = sent.then_some(now_iso.as_str());
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_REPORT_STATE_SQL)?;
        stmt.execute(params![guild_id, stream_key.as_str(), now_iso, reported_at])?;
        Ok(())
    }

    pub fn has_seen(&self, item_key: &str) -> DbResult<bool> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(HAS_SEEN_SQL)?;
        let found: Option<i64> = stmt
            .query_row(params![item_key], |row| row.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    pub fn has_seen_any<S: AsRef<str>>(&self, item_keys: &[S], start: usize) -> DbResult<bool> {
        if start >= item_keys.len() {
            return Ok(false);
        }
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(HAS_SEEN_SQL)?;
        for key in &item_keys[start..] {
            let found: Option<i64> = stmt
                .query_row(params![key.as_ref()], |row| row.get(0))
                .optional()?;
            if found.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn mark_seen(
        &self,
        item_key: &str,
        category: NewsCategory,
        published_at: &str,
        now: DateTime<Utc>,
    ) -> DbResult<bool> {
        let seen_at = format_iso_ms(now);
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(INSERT_SEEN_SQL)?;
        let changes = stmt.execute(params![item_key, category.as_str(), published_at, seen_at])?;
        Ok(changes > 0)
    }

    pub fn mark_seen_many(&self, entries: &[SeenNewsEntry], now: DateTime<Utc>) -> DbResult<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let seen_at = format_iso_ms(now);
        let mut inserted = 0usize;
        let mut conn = self.db.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(INSERT_SEEN_SQL)?;
            for entry in entries {
                for key in &entry.item_keys {
                    inserted += stmt.execute(params![
                        key,
                        entry.category.as_str(),
                        entry.published_at,
                        seen_at
                    ])?;
                }
            }
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Deletes rows from `seen_news_items` whose `seen_at` is strictly older than `now - days`.
    pub fn prune_older_than_days(&self, days: i64, now: DateTime<Utc>) -> DbResult<usize> {
        let cutoff = format_iso_ms(now - Duration::days(days));
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(PRUNE_OLD_SQL)?;
        Ok(stmt.execute(params![cutoff])?)
    }

    /// Convenience helper using the default 30-day retention policy.
    pub fn prune_expired(&self, now: DateTime<Utc>) -> DbResult<usize> {
        self.prune_older_than_days(SEEN_NEWS_RETENTION_DAYS, now)
    }
}
