import type Database from 'better-sqlite3';
import type { ConfigAuditEntry, LeagueChannelRoute, LeagueCode, ServerSettings } from '../domain/types.js';

interface ServerSettingsRow {
  guild_id: string;
  default_channel_id: string | null;
  health_channel_id: string | null;
  updated_by: string;
  updated_at: string;
}

interface LeagueRouteRow {
  guild_id: string;
  league_code: LeagueCode;
  channel_id: string;
  updated_by: string;
  updated_at: string;
}

interface AuditLogRow {
  id: number;
  guild_id: string;
  actor_id: string;
  actor_name: string;
  action: string;
  details: string;
  created_at: string;
}

export class SettingsRepository {
  constructor(private readonly db: Database.Database) {}

  getServerSettings(guildId: string): ServerSettings | null {
    const row = this.db
      .prepare(
        `SELECT guild_id, default_channel_id, health_channel_id, updated_by, updated_at
         FROM server_settings
         WHERE guild_id = ?`
      )
      .get(guildId) as ServerSettingsRow | undefined;

    if (!row) {
      return null;
    }

    return {
      guildId: row.guild_id,
      defaultChannelId: row.default_channel_id,
      healthChannelId: row.health_channel_id,
      updatedBy: row.updated_by,
      updatedAt: row.updated_at,
    };
  }

  setDefaultChannel(guildId: string, channelId: string, updatedBy: string): ServerSettings {
    const now = new Date().toISOString();
    this.db
      .prepare(
        `INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, updated_by, updated_at)
         VALUES (?, ?, NULL, ?, ?)
         ON CONFLICT(guild_id) DO UPDATE SET
           default_channel_id = excluded.default_channel_id,
           updated_by = excluded.updated_by,
           updated_at = excluded.updated_at`
      )
      .run(guildId, channelId, updatedBy, now);

    return this.getServerSettings(guildId)!;
  }

  setHealthChannel(guildId: string, channelId: string | null, updatedBy: string): ServerSettings {
    const now = new Date().toISOString();
    this.db
      .prepare(
        `INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, updated_by, updated_at)
         VALUES (?, NULL, ?, ?, ?)
         ON CONFLICT(guild_id) DO UPDATE SET
           health_channel_id = excluded.health_channel_id,
           updated_by = excluded.updated_by,
           updated_at = excluded.updated_at`
      )
      .run(guildId, channelId, updatedBy, now);

    return this.getServerSettings(guildId)!;
  }

  setLeagueChannelRoute(
    guildId: string,
    leagueCode: LeagueCode,
    channelId: string,
    updatedBy: string
  ): LeagueChannelRoute {
    const now = new Date().toISOString();
    this.db
      .prepare(
        `INSERT INTO league_channel_routes (guild_id, league_code, channel_id, updated_by, updated_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(guild_id, league_code) DO UPDATE SET
           channel_id = excluded.channel_id,
           updated_by = excluded.updated_by,
           updated_at = excluded.updated_at`
      )
      .run(guildId, leagueCode, channelId, updatedBy, now);

    return {
      guildId,
      leagueCode,
      channelId,
      updatedBy,
      updatedAt: now,
    };
  }

  deleteLeagueChannelRoute(guildId: string, leagueCode: LeagueCode): boolean {
    const result = this.db
      .prepare('DELETE FROM league_channel_routes WHERE guild_id = ? AND league_code = ?')
      .run(guildId, leagueCode);
    return result.changes > 0;
  }

  getLeagueChannelRoutes(guildId: string): LeagueChannelRoute[] {
    const rows = this.db
      .prepare(
        `SELECT guild_id, league_code, channel_id, updated_by, updated_at
         FROM league_channel_routes
         WHERE guild_id = ?
         ORDER BY league_code ASC`
      )
      .all(guildId) as LeagueRouteRow[];

    return rows.map((row) => ({
      guildId: row.guild_id,
      leagueCode: row.league_code,
      channelId: row.channel_id,
      updatedBy: row.updated_by,
      updatedAt: row.updated_at,
    }));
  }

  resolveChannelForLeague(guildId: string, leagueCode: LeagueCode): string | null {
    const override = this.db
      .prepare(
        `SELECT channel_id FROM league_channel_routes WHERE guild_id = ? AND league_code = ?`
      )
      .get(guildId, leagueCode) as { channel_id: string } | undefined;

    if (override) {
      return override.channel_id;
    }

    return this.getServerSettings(guildId)?.defaultChannelId ?? null;
  }

  recordAudit(
    guildId: string,
    actorId: string,
    actorName: string,
    action: string,
    details: string
  ): ConfigAuditEntry {
    const now = new Date().toISOString();
    const result = this.db
      .prepare(
        `INSERT INTO config_audit_log (guild_id, actor_id, actor_name, action, details, created_at)
         VALUES (?, ?, ?, ?, ?, ?)`
      )
      .run(guildId, actorId, actorName, action, details, now);

    return {
      id: Number(result.lastInsertRowid),
      guildId,
      actorId,
      actorName,
      action,
      details,
      createdAt: now,
    };
  }

  listRecentAudit(guildId: string, limit: number = 10): ConfigAuditEntry[] {
    const rows = this.db
      .prepare(
        `SELECT id, guild_id, actor_id, actor_name, action, details, created_at
         FROM config_audit_log
         WHERE guild_id = ?
         ORDER BY id DESC
         LIMIT ?`
      )
      .all(guildId, limit) as AuditLogRow[];

    return rows.map((row) => ({
      id: row.id,
      guildId: row.guild_id,
      actorId: row.actor_id,
      actorName: row.actor_name,
      action: row.action,
      details: row.details,
      createdAt: row.created_at,
    }));
  }
}
