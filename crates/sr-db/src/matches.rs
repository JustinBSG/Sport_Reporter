//! Tracked matches and dispatched events repository matching `src/db/matches.ts`
//! and the partial indexes in `migrations/003_poll_indexes.sql`.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{named_params, params, Connection, OptionalExtension, Row};
use sr_core::domain::{CanonicalMatch, LeagueCode, TrackedMatchRecord, TrackedMatchState};

use crate::database::Database;
use crate::error::{format_iso_ms, now_iso, parse_row_enum, DbResult};

const COUNT_TRACKED_SQL: &str = "SELECT COUNT(*) FROM tracked_matches";

const GET_BY_DEDUP_SQL: &str =
    "SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
            home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
            status, final_confirm_count, last_payload_json, updated_at
     FROM tracked_matches
     WHERE dedup_key = ?1";

const GET_BY_EXTERNAL_SQL: &str =
    "SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
            home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
            status, final_confirm_count, last_payload_json, updated_at
     FROM tracked_matches
     WHERE league_code = ?1 AND external_match_id = ?2
     LIMIT 1";

const UPSERT_SCHEDULED_SQL: &str = "INSERT INTO tracked_matches (
       league_code, source, external_match_id, dedup_key, tournament_name,
       home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
       status, final_confirm_count, last_payload_json, updated_at
     )
     VALUES (
       :league_code, :source, :external_match_id, :dedup_key, :tournament_name,
       :home_team_id, :away_team_id, :home_name, :away_name, :scheduled_start_utc,
       :status, 0, '{}', :updated_at
     )
     ON CONFLICT(dedup_key) DO UPDATE SET
       source = excluded.source,
       external_match_id = excluded.external_match_id,
       tournament_name = excluded.tournament_name,
       home_name = excluded.home_name,
       away_name = excluded.away_name,
       scheduled_start_utc = excluded.scheduled_start_utc,
       updated_at = excluded.updated_at
     WHERE status NOT IN ('FINAL_SENT', 'FINAL_SKIPPED', 'CANCELLED', 'TIMED_OUT')";

const UPDATE_STATE_SQL: &str = "UPDATE tracked_matches
     SET status = ?1,
         final_confirm_count = ?2,
         last_payload_json = ?3,
         updated_at = ?4
     WHERE dedup_key = ?5";

// Match the partial indexes in 003_poll_indexes. Old unsubscribed fixtures can
// stay SCHEDULED forever, so seek by window end instead of scanning their history.
const LIST_ACTIVE_WINDOW_SQL: &str =
    "SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
            home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
            status, final_confirm_count, last_payload_json, updated_at
     FROM tracked_matches tm
     WHERE league_code = :league_code AND status IN ('IN_PROGRESS', 'FINAL_PENDING')
       AND EXISTS (
         SELECT 1 FROM subscriptions s
         WHERE s.guild_id = :guild_id AND s.league_code = tm.league_code
           AND s.external_team_id IN (tm.home_team_id, tm.away_team_id)
       )
     UNION ALL
     SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
            home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
            status, final_confirm_count, last_payload_json, updated_at
     FROM tracked_matches tm
     WHERE league_code = :league_code AND status IN ('SCHEDULED', 'POSTPONED')
       AND max(unixepoch(scheduled_start_utc, 'subsec') + 21600,
               coalesce(unixepoch(updated_at, 'subsec'), 0) + 7200) >= :now
       AND unixepoch(scheduled_start_utc, 'subsec') <= :latest_start
       AND EXISTS (
         SELECT 1 FROM subscriptions s
         WHERE s.guild_id = :guild_id AND s.league_code = tm.league_code
           AND s.external_team_id IN (tm.home_team_id, tm.away_team_id)
       )
     ORDER BY scheduled_start_utc";

const LIST_LIVE_MATCHES_SQL: &str = "SELECT league_code, status, last_payload_json
     FROM tracked_matches tm
     WHERE status IN ('IN_PROGRESS', 'FINAL_PENDING')
       AND EXISTS (
         SELECT 1 FROM subscriptions s
         WHERE s.guild_id = :guild_id AND s.league_code = tm.league_code
           AND s.external_team_id IN (tm.home_team_id, tm.away_team_id)
       )";

const LIST_UPCOMING_SQL: &str =
    "SELECT id, league_code, source, external_match_id, dedup_key, tournament_name,
            home_team_id, away_team_id, home_name, away_name, scheduled_start_utc,
            status, final_confirm_count, last_payload_json, updated_at
     FROM tracked_matches tm
     WHERE status NOT IN ('FINAL_SENT', 'FINAL_SKIPPED', 'CANCELLED', 'TIMED_OUT')
       AND (status IN ('IN_PROGRESS', 'FINAL_PENDING') OR scheduled_start_utc >= :since)
       AND EXISTS (
         SELECT 1 FROM subscriptions s
         WHERE s.guild_id = :guild_id AND s.league_code = tm.league_code
           AND s.external_team_id IN (tm.home_team_id, tm.away_team_id)
       )
     ORDER BY scheduled_start_utc
     LIMIT :limit";

const HAS_DISPATCHED_SQL: &str = "SELECT 1 FROM dispatched_events
     WHERE guild_id = ?1 AND channel_id = ?2 AND match_dedup_key = ?3 AND event_type = ?4";

const GET_DISPATCHED_MSG_SQL: &str = "SELECT discord_message_id FROM dispatched_events
     WHERE guild_id = ?1 AND channel_id = ?2 AND match_dedup_key = ?3 AND event_type = ?4";

const INSERT_DISPATCHED_SQL: &str = "INSERT OR IGNORE INTO dispatched_events (
       guild_id, channel_id, match_dedup_key, event_type, discord_message_id, sent_at
     )
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

const UPSERT_DISPATCHED_SQL: &str = "INSERT INTO dispatched_events (
       guild_id, channel_id, match_dedup_key, event_type, discord_message_id, sent_at
     )
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
     ON CONFLICT(guild_id, channel_id, match_dedup_key, event_type) DO UPDATE SET
       discord_message_id = excluded.discord_message_id,
       sent_at = excluded.sent_at";

const HAS_RECENT_MATCH_SQL: &str = "SELECT 1 FROM tracked_matches
     WHERE league_code = ?1
       AND (home_team_id = ?2 OR away_team_id = ?3)
       AND status IN ('IN_PROGRESS', 'FINAL_PENDING', 'FINAL_SENT', 'FINAL_SKIPPED')
       AND scheduled_start_utc >= ?4
       AND scheduled_start_utc <= ?5
     LIMIT 1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveMatch {
    pub league_code: LeagueCode,
    pub status: TrackedMatchState,
    pub last_payload_json: String,
}

fn map_match_row(row: &Row<'_>) -> rusqlite::Result<TrackedMatchRecord> {
    let league_raw: String = row.get(1)?;
    let status_raw: String = row.get(11)?;
    Ok(TrackedMatchRecord {
        id: row.get(0)?,
        league_code: parse_row_enum(1, league_raw)?,
        source: row.get(2)?,
        external_match_id: row.get(3)?,
        dedup_key: row.get(4)?,
        tournament_name: row.get(5)?,
        home_team_id: row.get(6)?,
        away_team_id: row.get(7)?,
        home_name: row.get(8)?,
        away_name: row.get(9)?,
        scheduled_start_utc: row.get(10)?,
        status: parse_row_enum(11, status_raw)?,
        final_confirm_count: row.get(12)?,
        last_payload_json: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn upsert_scheduled_with_conn(
    conn: &Connection,
    m: &CanonicalMatch,
    initial_state: TrackedMatchState,
    now: &str,
) -> DbResult<()> {
    let mut stmt = conn.prepare_cached(UPSERT_SCHEDULED_SQL)?;
    stmt.execute(named_params! {
        ":league_code": m.league_code.as_str(),
        ":source": m.source,
        ":external_match_id": m.external_match_id,
        ":dedup_key": m.dedup_key,
        ":tournament_name": m.tournament_name,
        ":home_team_id": m.home_team_id,
        ":away_team_id": m.away_team_id,
        ":home_name": m.home_name,
        ":away_name": m.away_name,
        ":scheduled_start_utc": m.scheduled_start_utc,
        ":status": initial_state.as_str(),
        ":updated_at": now,
    })?;
    Ok(())
}

#[derive(Clone)]
pub struct MatchRepository {
    db: Database,
}

impl MatchRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn count_tracked_matches(&self) -> DbResult<i64> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(COUNT_TRACKED_SQL)?;
        Ok(stmt.query_row([], |row| row.get(0))?)
    }

    pub fn get_by_dedup_key(&self, dedup_key: &str) -> DbResult<Option<TrackedMatchRecord>> {
        let conn = self.db.lock()?;
        Self::get_by_dedup_key_with_conn(&conn, dedup_key)
    }

    fn get_by_dedup_key_with_conn(
        conn: &Connection,
        dedup_key: &str,
    ) -> DbResult<Option<TrackedMatchRecord>> {
        let mut stmt = conn.prepare_cached(GET_BY_DEDUP_SQL)?;
        Ok(stmt
            .query_row(params![dedup_key], map_match_row)
            .optional()?)
    }

    pub fn get_by_external_match_id(
        &self,
        league_code: LeagueCode,
        external_match_id: &str,
    ) -> DbResult<Option<TrackedMatchRecord>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(GET_BY_EXTERNAL_SQL)?;
        Ok(stmt
            .query_row(
                params![league_code.as_str(), external_match_id],
                map_match_row,
            )
            .optional()?)
    }

    pub fn sync_schedule<F>(&self, matches: &[CanonicalMatch], mut initial_state: F) -> DbResult<()>
    where
        F: FnMut(&CanonicalMatch) -> TrackedMatchState,
    {
        let now = now_iso();
        let mut conn = self.db.lock()?;
        let tx = conn.transaction()?;
        for m in matches {
            upsert_scheduled_with_conn(&tx, m, initial_state(m), &now)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_scheduled_match(
        &self,
        m: &CanonicalMatch,
        initial_state: TrackedMatchState,
    ) -> DbResult<TrackedMatchRecord> {
        let now = now_iso();
        let conn = self.db.lock()?;
        upsert_scheduled_with_conn(&conn, m, initial_state, &now)?;
        Self::get_by_dedup_key_with_conn(&conn, &m.dedup_key)?.ok_or_else(|| {
            crate::error::DbError::MissingRow(format!(
                "Tracked match missing immediately after upsert: {}",
                m.dedup_key
            ))
        })
    }

    pub fn update_match_state(
        &self,
        dedup_key: &str,
        state: TrackedMatchState,
        final_confirm_count: i64,
        last_payload_json: &str,
        updated_at: Option<&str>,
    ) -> DbResult<()> {
        let owned_now;
        let ts = match updated_at {
            Some(value) => value,
            None => {
                owned_now = now_iso();
                &owned_now
            }
        };
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPDATE_STATE_SQL)?;
        stmt.execute(params![
            state.as_str(),
            final_confirm_count,
            last_payload_json,
            ts,
            dedup_key
        ])?;
        Ok(())
    }

    pub fn list_active_window_matches(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
        now: DateTime<Utc>,
    ) -> DbResult<Vec<TrackedMatchRecord>> {
        let seconds = (now.timestamp_millis() as f64) / 1000.0;
        let latest_start = seconds + (75 * 60) as f64;
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(LIST_ACTIVE_WINDOW_SQL)?;
        let rows = stmt.query_map(
            named_params! {
                ":guild_id": guild_id,
                ":league_code": league_code.as_str(),
                ":latest_start": latest_start,
                ":now": seconds,
            },
            map_match_row,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_live_matches(&self, guild_id: &str) -> DbResult<Vec<LiveMatch>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(LIST_LIVE_MATCHES_SQL)?;
        let rows = stmt.query_map(named_params! { ":guild_id": guild_id }, |row| {
            let league_raw: String = row.get(0)?;
            let status_raw: String = row.get(1)?;
            Ok(LiveMatch {
                league_code: parse_row_enum(0, league_raw)?,
                status: parse_row_enum(1, status_raw)?,
                last_payload_json: row.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_upcoming_tracked_matches_for_guild(
        &self,
        guild_id: &str,
        limit: i64,
        now: DateTime<Utc>,
    ) -> DbResult<Vec<TrackedMatchRecord>> {
        let since = format_iso_ms(now - Duration::hours(6));
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(LIST_UPCOMING_SQL)?;
        let rows = stmt.query_map(
            named_params! {
                ":guild_id": guild_id,
                ":since": since,
                ":limit": limit,
            },
            map_match_row,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn has_dispatched_event(
        &self,
        guild_id: &str,
        channel_id: &str,
        match_dedup_key: &str,
        event_type: &str,
    ) -> DbResult<bool> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(HAS_DISPATCHED_SQL)?;
        let found: Option<i64> = stmt
            .query_row(
                params![guild_id, channel_id, match_dedup_key, event_type],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn get_dispatched_message_id(
        &self,
        guild_id: &str,
        channel_id: &str,
        match_dedup_key: &str,
        event_type: &str,
    ) -> DbResult<Option<String>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(GET_DISPATCHED_MSG_SQL)?;
        let row: Option<Option<String>> = stmt
            .query_row(
                params![guild_id, channel_id, match_dedup_key, event_type],
                |row| row.get(0),
            )
            .optional()?;
        Ok(row.flatten())
    }

    pub fn record_dispatched_event(
        &self,
        guild_id: &str,
        channel_id: &str,
        match_dedup_key: &str,
        event_type: &str,
        discord_message_id: Option<&str>,
    ) -> DbResult<bool> {
        let now = now_iso();
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(INSERT_DISPATCHED_SQL)?;
        let changes = stmt.execute(params![
            guild_id,
            channel_id,
            match_dedup_key,
            event_type,
            discord_message_id,
            now
        ])?;
        Ok(changes > 0)
    }

    pub fn upsert_dispatched_event(
        &self,
        guild_id: &str,
        channel_id: &str,
        match_dedup_key: &str,
        event_type: &str,
        discord_message_id: Option<&str>,
    ) -> DbResult<()> {
        let now = now_iso();
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_DISPATCHED_SQL)?;
        stmt.execute(params![
            guild_id,
            channel_id,
            match_dedup_key,
            event_type,
            discord_message_id,
            now
        ])?;
        Ok(())
    }

    pub fn has_recent_match_within_hours(
        &self,
        league_code: LeagueCode,
        external_team_id: &str,
        hours: f64,
        now: DateTime<Utc>,
    ) -> DbResult<bool> {
        let window_ms = (hours * 3_600_000.0).round() as i64;
        let window_start = format_iso_ms(now - Duration::milliseconds(window_ms));
        let now_str = format_iso_ms(now);
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(HAS_RECENT_MATCH_SQL)?;
        let found: Option<i64> = stmt
            .query_row(
                params![
                    league_code.as_str(),
                    external_team_id,
                    external_team_id,
                    window_start,
                    now_str
                ],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }
}
