//! Guild settings, league channel routing, and config audit log repository
//! matching `src/db/repositories.ts`.

use rusqlite::{params, Connection, OptionalExtension, Row};
use sr_core::domain::{ConfigAuditEntry, LeagueChannelRoute, LeagueCode, ServerSettings};

use crate::database::Database;
use crate::error::{now_iso, parse_row_enum, DbResult};

const GET_SETTINGS_SQL: &str =
    "SELECT guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at
     FROM server_settings
     WHERE guild_id = ?1";

const UPSERT_DEFAULT_CHANNEL_SQL: &str =
    "INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
     VALUES (?1, ?2, NULL, NULL, ?3, ?4)
     ON CONFLICT(guild_id) DO UPDATE SET
       default_channel_id = excluded.default_channel_id,
       updated_by = excluded.updated_by,
       updated_at = excluded.updated_at
     RETURNING guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at";

const UPSERT_HEALTH_CHANNEL_SQL: &str =
    "INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
     VALUES (?1, NULL, ?2, NULL, ?3, ?4)
     ON CONFLICT(guild_id) DO UPDATE SET
       health_channel_id = excluded.health_channel_id,
       updated_by = excluded.updated_by,
       updated_at = excluded.updated_at
     RETURNING guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at";

const UPSERT_NEWS_CHANNEL_SQL: &str =
    "INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
     VALUES (?1, NULL, NULL, ?2, ?3, ?4)
     ON CONFLICT(guild_id) DO UPDATE SET
       news_channel_id = excluded.news_channel_id,
       updated_by = excluded.updated_by,
       updated_at = excluded.updated_at
     RETURNING guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at";

const UPSERT_LEAGUE_ROUTE_SQL: &str =
    "INSERT INTO league_channel_routes (guild_id, league_code, channel_id, updated_by, updated_at)
     VALUES (?1, ?2, ?3, ?4, ?5)
     ON CONFLICT(guild_id, league_code) DO UPDATE SET
       channel_id = excluded.channel_id,
       updated_by = excluded.updated_by,
       updated_at = excluded.updated_at";

const DELETE_LEAGUE_ROUTE_SQL: &str =
    "DELETE FROM league_channel_routes WHERE guild_id = ?1 AND league_code = ?2";

const GET_LEAGUE_ROUTES_SQL: &str =
    "SELECT guild_id, league_code, channel_id, updated_by, updated_at
     FROM league_channel_routes
     WHERE guild_id = ?1
     ORDER BY league_code ASC";

const RESOLVE_LEAGUE_ROUTE_SQL: &str =
    "SELECT channel_id FROM league_channel_routes WHERE guild_id = ?1 AND league_code = ?2";

const INSERT_AUDIT_SQL: &str =
    "INSERT INTO config_audit_log (guild_id, actor_id, actor_name, action, details, created_at)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

const LIST_RECENT_AUDIT_SQL: &str =
    "SELECT id, guild_id, actor_id, actor_name, action, details, created_at
     FROM config_audit_log
     WHERE guild_id = ?1
     ORDER BY id DESC
     LIMIT ?2";

fn map_server_settings_row(row: &Row<'_>) -> rusqlite::Result<ServerSettings> {
    Ok(ServerSettings {
        guild_id: row.get(0)?,
        default_channel_id: row.get(1)?,
        health_channel_id: row.get(2)?,
        news_channel_id: row.get(3)?,
        updated_by: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn map_league_route_row(row: &Row<'_>) -> rusqlite::Result<LeagueChannelRoute> {
    let league_raw: String = row.get(1)?;
    Ok(LeagueChannelRoute {
        guild_id: row.get(0)?,
        league_code: parse_row_enum(1, league_raw)?,
        channel_id: row.get(2)?,
        updated_by: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn map_audit_row(row: &Row<'_>) -> rusqlite::Result<ConfigAuditEntry> {
    Ok(ConfigAuditEntry {
        id: row.get(0)?,
        guild_id: row.get(1)?,
        actor_id: row.get(2)?,
        actor_name: row.get(3)?,
        action: row.get(4)?,
        details: row.get(5)?,
        created_at: row.get(6)?,
    })
}

#[derive(Clone)]
pub struct SettingsRepository {
    db: Database,
}

impl SettingsRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn get_server_settings(&self, guild_id: &str) -> DbResult<Option<ServerSettings>> {
        let conn = self.db.lock()?;
        Self::get_server_settings_with_conn(&conn, guild_id)
    }

    fn get_server_settings_with_conn(
        conn: &Connection,
        guild_id: &str,
    ) -> DbResult<Option<ServerSettings>> {
        let mut stmt = conn.prepare_cached(GET_SETTINGS_SQL)?;
        Ok(stmt
            .query_row(params![guild_id], map_server_settings_row)
            .optional()?)
    }

    pub fn set_default_channel(
        &self,
        guild_id: &str,
        channel_id: &str,
        updated_by: &str,
    ) -> DbResult<ServerSettings> {
        let now = now_iso();
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_DEFAULT_CHANNEL_SQL)?;
        Ok(stmt.query_row(
            params![guild_id, channel_id, updated_by, now],
            map_server_settings_row,
        )?)
    }

    pub fn set_health_channel(
        &self,
        guild_id: &str,
        channel_id: Option<&str>,
        updated_by: &str,
    ) -> DbResult<ServerSettings> {
        let now = now_iso();
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_HEALTH_CHANNEL_SQL)?;
        Ok(stmt.query_row(
            params![guild_id, channel_id, updated_by, now],
            map_server_settings_row,
        )?)
    }

    pub fn set_news_channel(
        &self,
        guild_id: &str,
        channel_id: Option<&str>,
        updated_by: &str,
    ) -> DbResult<ServerSettings> {
        let now = now_iso();
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(UPSERT_NEWS_CHANNEL_SQL)?;
        Ok(stmt.query_row(
            params![guild_id, channel_id, updated_by, now],
            map_server_settings_row,
        )?)
    }

    pub fn set_league_channel_route(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
        channel_id: &str,
        updated_by: &str,
    ) -> DbResult<LeagueChannelRoute> {
        let conn = self.db.lock()?;
        Self::set_league_channel_route_with_conn(
            &conn,
            guild_id,
            league_code,
            channel_id,
            updated_by,
        )
    }

    pub(crate) fn set_league_channel_route_with_conn(
        conn: &Connection,
        guild_id: &str,
        league_code: LeagueCode,
        channel_id: &str,
        updated_by: &str,
    ) -> DbResult<LeagueChannelRoute> {
        let now = now_iso();
        let mut stmt = conn.prepare_cached(UPSERT_LEAGUE_ROUTE_SQL)?;
        stmt.execute(params![
            guild_id,
            league_code.as_str(),
            channel_id,
            updated_by,
            now
        ])?;
        Ok(LeagueChannelRoute {
            guild_id: guild_id.to_owned(),
            league_code,
            channel_id: channel_id.to_owned(),
            updated_by: updated_by.to_owned(),
            updated_at: now,
        })
    }

    pub fn delete_league_channel_route(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
    ) -> DbResult<bool> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(DELETE_LEAGUE_ROUTE_SQL)?;
        let changes = stmt.execute(params![guild_id, league_code.as_str()])?;
        Ok(changes > 0)
    }

    pub fn get_league_channel_routes(&self, guild_id: &str) -> DbResult<Vec<LeagueChannelRoute>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(GET_LEAGUE_ROUTES_SQL)?;
        let rows = stmt.query_map(params![guild_id], map_league_route_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn resolve_league_override_with_conn(
        conn: &Connection,
        guild_id: &str,
        league_code: LeagueCode,
    ) -> DbResult<Option<String>> {
        let mut stmt = conn.prepare_cached(RESOLVE_LEAGUE_ROUTE_SQL)?;
        Ok(stmt
            .query_row(params![guild_id, league_code.as_str()], |row| row.get(0))
            .optional()?)
    }

    pub fn resolve_channel_for_league(
        &self,
        guild_id: &str,
        league_code: LeagueCode,
    ) -> DbResult<Option<String>> {
        let conn = self.db.lock()?;
        if let Some(channel_id) =
            Self::resolve_league_override_with_conn(&conn, guild_id, league_code)?
        {
            return Ok(Some(channel_id));
        }
        Ok(Self::get_server_settings_with_conn(&conn, guild_id)?
            .and_then(|settings| settings.default_channel_id))
    }

    pub fn resolve_news_channel(
        &self,
        guild_id: &str,
        fallback_league: Option<LeagueCode>,
    ) -> DbResult<Option<String>> {
        let conn = self.db.lock()?;
        let settings = Self::get_server_settings_with_conn(&conn, guild_id)?;
        if let Some(news_channel_id) = settings.as_ref().and_then(|s| s.news_channel_id.clone()) {
            return Ok(Some(news_channel_id));
        }
        if let Some(league) = fallback_league {
            if let Some(override_channel) =
                Self::resolve_league_override_with_conn(&conn, guild_id, league)?
            {
                return Ok(Some(override_channel));
            }
        }
        Ok(settings.and_then(|s| s.default_channel_id))
    }

    pub fn record_audit(
        &self,
        guild_id: &str,
        actor_id: &str,
        actor_name: &str,
        action: &str,
        details: &str,
    ) -> DbResult<ConfigAuditEntry> {
        let conn = self.db.lock()?;
        Self::record_audit_with_conn(&conn, guild_id, actor_id, actor_name, action, details)
    }

    pub(crate) fn record_audit_with_conn(
        conn: &Connection,
        guild_id: &str,
        actor_id: &str,
        actor_name: &str,
        action: &str,
        details: &str,
    ) -> DbResult<ConfigAuditEntry> {
        let now = now_iso();
        let mut stmt = conn.prepare_cached(INSERT_AUDIT_SQL)?;
        stmt.execute(params![
            guild_id, actor_id, actor_name, action, details, now
        ])?;
        let id = conn.last_insert_rowid();
        Ok(ConfigAuditEntry {
            id,
            guild_id: guild_id.to_owned(),
            actor_id: actor_id.to_owned(),
            actor_name: actor_name.to_owned(),
            action: action.to_owned(),
            details: details.to_owned(),
            created_at: now,
        })
    }

    pub fn list_recent_audit(&self, guild_id: &str, limit: i64) -> DbResult<Vec<ConfigAuditEntry>> {
        let conn = self.db.lock()?;
        let mut stmt = conn.prepare_cached(LIST_RECENT_AUDIT_SQL)?;
        let rows = stmt.query_map(params![guild_id, limit], map_audit_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}
