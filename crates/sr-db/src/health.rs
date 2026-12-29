//! Provider health tracking repository matching `src/db/health.ts`.

use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row};
use sr_core::domain::ProviderHealthRecord;

use crate::database::Database;
use crate::error::{format_iso_ms, DbResult};

const GET_PROVIDER_SQL: &str =
    "SELECT provider_name, last_success_at, last_error_at, consecutive_failures,
            last_http_status, last_error_snippet, last_alert_sent_at
     FROM provider_health
     WHERE provider_name = ?1";

const LIST_PROVIDERS_SQL: &str =
    "SELECT provider_name, last_success_at, last_error_at, consecutive_failures,
            last_http_status, last_error_snippet, last_alert_sent_at
     FROM provider_health
     ORDER BY provider_name ASC";

const UPSERT_SUCCESS_SQL: &str = "INSERT INTO provider_health (
       provider_name, last_success_at, last_error_at, consecutive_failures,
       last_http_status, last_error_snippet, last_alert_sent_at
     )
     VALUES (?1, ?2, NULL, 0, NULL, NULL, NULL)
     ON CONFLICT(provider_name) DO UPDATE SET
       last_success_at = excluded.last_success_at,
       consecutive_failures = 0,
       last_http_status = NULL,
       last_error_snippet = NULL
     RETURNING provider_name, last_success_at, last_error_at, consecutive_failures,
               last_http_status, last_error_snippet, last_alert_sent_at";

const UPSERT_FAILURE_SQL: &str = "INSERT INTO provider_health (
       provider_name, last_success_at, last_error_at, consecutive_failures,
       last_http_status, last_error_snippet, last_alert_sent_at
     )
     VALUES (?1, NULL, ?2, 1, ?3, ?4, NULL)
     ON CONFLICT(provider_name) DO UPDATE SET
       last_error_at = excluded.last_error_at,
       consecutive_failures = provider_health.consecutive_failures + 1,
       last_http_status = excluded.last_http_status,
       last_error_snippet = excluded.last_error_snippet
     RETURNING provider_name, last_success_at, last_error_at, consecutive_failures,
               last_http_status, last_error_snippet, last_alert_sent_at";

const MARK_ALERT_SENT_SQL: &str = "UPDATE provider_health
     SET last_alert_sent_at = ?1
     WHERE provider_name = ?2";

fn map_health_row(row: &Row<'_>) -> rusqlite::Result<ProviderHealthRecord> {
    Ok(ProviderHealthRecord {
        provider_name: row.get(0)?,
        last_success_at: row.get(1)?,
        last_error_at: row.get(2)?,
        consecutive_failures: row.get(3)?,
        last_http_status: row.get(4)?,
        last_error_snippet: row.get(5)?,
        last_alert_sent_at: row.get(6)?,
    })
}

fn sanitize_snippet(raw: &str) -> String {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        "Unknown upstream error".to_owned()
    } else {
        normalized.chars().take(300).collect()
    }
}

#[derive(Clone)]
pub struct HealthRepository {
    db: Database,
}

impl HealthRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn get_provider_health(
        &self,
        provider_name: &str,
    ) -> DbResult<Option<ProviderHealthRecord>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(GET_PROVIDER_SQL)?;
        Ok(stmt
            .query_row(params![provider_name], map_health_row)
            .optional()?)
    }

    pub fn list_provider_health(&self) -> DbResult<Vec<ProviderHealthRecord>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(LIST_PROVIDERS_SQL)?;
        let rows = stmt.query_map([], map_health_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn record_success(
        &self,
        provider_name: &str,
        now: DateTime<Utc>,
    ) -> DbResult<ProviderHealthRecord> {
        let timestamp = format_iso_ms(now);
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_SUCCESS_SQL)?;
        Ok(stmt.query_row(params![provider_name, timestamp], map_health_row)?)
    }

    pub fn record_failure(
        &self,
        provider_name: &str,
        http_status: Option<i64>,
        error_snippet: &str,
        now: DateTime<Utc>,
    ) -> DbResult<ProviderHealthRecord> {
        let timestamp = format_iso_ms(now);
        let snippet = sanitize_snippet(error_snippet);
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_FAILURE_SQL)?;
        Ok(stmt.query_row(
            params![provider_name, timestamp, http_status, snippet],
            map_health_row,
        )?)
    }

    pub fn mark_alert_sent(&self, provider_name: &str, now: DateTime<Utc>) -> DbResult<()> {
        let timestamp = format_iso_ms(now);
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(MARK_ALERT_SENT_SQL)?;
        stmt.execute(params![timestamp, provider_name])?;
        Ok(())
    }
}
