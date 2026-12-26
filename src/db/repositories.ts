import type Database from 'better-sqlite3';
import type { ConfigAuditEntry, LeagueChannelRoute, LeagueCode, ServerSettings } from '../domain/types.js';

interface ServerSettingsRow {
  guild_id: string;
  default_channel_id: string | null;
  health_channel_id: string | null;
  news_channel_id: string | null;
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

function mapServerSettingsRow(row: ServerSettingsRow): ServerSettings {
  return {
    guildId: row.guild_id,
    defaultChannelId: row.default_channel_id,
    healthChannelId: row.health_channel_id,
    newsChannelId: row.news_channel_id ?? null,
    updatedBy: row.updated_by,
    updatedAt: row.updated_at,
  };
}

export class SettingsRepository {
  private readonly getSettingsStmt: Database.Statement;
  private readonly upsertDefaultChannelStmt: Database.Statement;
  private readonly upsertHealthChannelStmt: Database.Statement;
  private readonly upsertNewsChannelStmt: Database.Statement;
  private readonly upsertLeagueRouteStmt: Database.Statement;
  private readonly deleteLeagueRouteStmt: Database.Statement;
  private readonly getLeagueRoutesStmt: Database.Statement;
  private readonly resolveLeagueRouteStmt: Database.Statement;
  private readonly insertAuditStmt: Database.Statement;
  private readonly listRecentAuditStmt: Database.Statement;

  constructor(private readonly db: Database.Database) {
    this.getSettingsStmt = this.db.prepare(
      `SELECT guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at
       FROM server_settings
       WHERE guild_id = ?`
    );
    this.upsertDefaultChannelStmt = this.db.prepare(
      `INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
       VALUES (?, ?, NULL, NULL, ?, ?)
       ON CONFLICT(guild_id) DO UPDATE SET
         default_channel_id = excluded.default_channel_id,
         updated_by = excluded.updated_by,
         updated_at = excluded.updated_at
       RETURNING guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at`
    );
    this.upsertHealthChannelStmt = this.db.prepare(
      `INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
       VALUES (?, NULL, ?, NULL, ?, ?)
       ON CONFLICT(guild_id) DO UPDATE SET
         health_channel_id = excluded.health_channel_id,
         updated_by = excluded.updated_by,
         updated_at = excluded.updated_at
       RETURNING guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at`
    );
    this.upsertNewsChannelStmt = this.db.prepare(
      `INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
       VALUES (?, NULL, NULL, ?, ?, ?)
       ON CONFLICT(guild_id) DO UPDATE SET
         news_channel_id = excluded.news_channel_id,
         updated_by = excluded.updated_by,
         updated_at = excluded.updated_at
       RETURNING guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at`
    );
    this.upsertLeagueRouteStmt = this.db.prepare(
      `INSERT INTO league_channel_routes (guild_id, league_code, channel_id, updated_by, updated_at)
       VALUES (?, ?, ?, ?, ?)
       ON CONFLICT(guild_id, league_code) DO UPDATE SET
         channel_id = excluded.channel_id,
         updated_by = excluded.updated_by,
         updated_at = excluded.updated_at`
    );
    this.deleteLeagueRouteStmt = this.db.prepare(
      'DELETE FROM league_channel_routes WHERE guild_id = ? AND league_code = ?'
    );
    this.getLeagueRoutesStmt = this.db.prepare(
      `SELECT guild_id, league_code, channel_id, updated_by, updated_at
       FROM league_channel_routes
       WHERE guild_id = ?
       ORDER BY league_code ASC`
    );
    this.resolveLeagueRouteStmt = this.db.prepare(
      `SELECT channel_id FROM league_channel_routes WHERE guild_id = ? AND league_code = ?`
    );
    this.insertAuditStmt = this.db.prepare(
      `INSERT INTO config_audit_log (guild_id, actor_id, actor_name, action, details, created_at)
       VALUES (?, ?, ?, ?, ?, ?)`
    );
    this.listRecentAuditStmt = this.db.prepare(
      `SELECT id, guild_id, actor_id, actor_name, action, details, created_at
       FROM config_audit_log
       WHERE guild_id = ?
       ORDER BY id DESC
       LIMIT ?`
    );
  }

  getServerSettings(guildId: string): ServerSettings | null {
    const row = this.getSettingsStmt.get(guildId) as ServerSettingsRow | undefined;

    if (!row) {
      return null;
    }

    return mapServerSettingsRow(row);
  }

  setDefaultChannel(guildId: string, channelId: string, updatedBy: string): ServerSettings {
    const now = new Date().toISOString();
    const row = this.upsertDefaultChannelStmt.get(guildId, channelId, updatedBy, now) as ServerSettingsRow;
    return mapServerSettingsRow(row);
  }

  setHealthChannel(guildId: string, channelId: string | null, updatedBy: string): ServerSettings {
    const now = new Date().toISOString();
    const row = this.upsertHealthChannelStmt.get(guildId, channelId, updatedBy, now) as ServerSettingsRow;
    return mapServerSettingsRow(row);
  }

  setNewsChannel(guildId: string, channelId: string | null, updatedBy: string): ServerSettings {
    const now = new Date().toISOString();
    const row = this.upsertNewsChannelStmt.get(guildId, channelId, updatedBy, now) as ServerSettingsRow;
    return mapServerSettingsRow(row);
  }

  setLeagueChannelRoute(
    guildId: string,
    leagueCode: LeagueCode,
    channelId: string,
    updatedBy: string
  ): LeagueChannelRoute {
    const now = new Date().toISOString();
    this.upsertLeagueRouteStmt.run(guildId, leagueCode, channelId, updatedBy, now);

    return {
      guildId,
      leagueCode,
      channelId,
      updatedBy,
      updatedAt: now,
    };
  }

  deleteLeagueChannelRoute(guildId: string, leagueCode: LeagueCode): boolean {
    const result = this.deleteLeagueRouteStmt.run(guildId, leagueCode);
    return result.changes > 0;
  }

  getLeagueChannelRoutes(guildId: string): LeagueChannelRoute[] {
    const rows = this.getLeagueRoutesStmt.all(guildId) as LeagueRouteRow[];

    return rows.map((row) => ({
      guildId: row.guild_id,
      leagueCode: row.league_code,
      channelId: row.channel_id,
      updatedBy: row.updated_by,
      updatedAt: row.updated_at,
    }));
  }

  resolveChannelForLeague(guildId: string, leagueCode: LeagueCode): string | null {
    const override = this.resolveLeagueRouteStmt.get(guildId, leagueCode) as
      | { channel_id: string }
      | undefined;

    if (override) {
      return override.channel_id;
    }

    return this.getServerSettings(guildId)?.defaultChannelId ?? null;
  }

  resolveNewsChannel(guildId: string, fallbackLeague?: LeagueCode): string | null {
    const settings = this.getServerSettings(guildId);
    if (settings?.newsChannelId) {
      return settings.newsChannelId;
    }

    if (fallbackLeague) {
      const override = this.resolveLeagueRouteStmt.get(guildId, fallbackLeague) as
        | { channel_id: string }
        | undefined;
      if (override) {
        return override.channel_id;
      }
    }

    return settings?.defaultChannelId ?? null;
  }

  recordAudit(
    guildId: string,
    actorId: string,
    actorName: string,
    action: string,
    details: string
  ): ConfigAuditEntry {
    const now = new Date().toISOString();
    const result = this.insertAuditStmt.run(guildId, actorId, actorName, action, details, now);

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
    const rows = this.listRecentAuditStmt.all(guildId, limit) as AuditLogRow[];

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
