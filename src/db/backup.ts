import fs from 'node:fs';
import path from 'node:path';
import type Database from 'better-sqlite3';
import { z } from 'zod';
import type { AppLogger } from '../core/logger.js';
import type { LeagueCode } from '../domain/types.js';
import type { SettingsRepository } from './repositories.js';
import type { SubscriptionRepository } from './subscriptions.js';

const DAILY_BACKUP_FILE_RE = /^sport_reporter_(\d{4}-\d{2}-\d{2})\.db$/;
const DEFAULT_RETENTION_DAYS = 7;

export interface DailyBackupOptions {
  retentionDays?: number;
  nowProvider?: () => Date;
  logger?: AppLogger;
}

export interface DailyBackupResult {
  backupPath: string;
  prunedFiles: string[];
}

export interface ConfigImportActor {
  id: string;
  name: string;
}

export interface ConfigImportSummary {
  restoredRoutes: number;
  restoredSubscriptions: number;
  defaultChannelId: string | null;
  healthChannelId: string | null;
}

export const configSnapshotSchema = z.object({
  version: z.literal(1),
  exportedAt: z.string().min(1),
  guildId: z.string().min(1),
  settings: z.object({
    defaultChannelId: z.string().nullable(),
    healthChannelId: z.string().nullable(),
    newsChannelId: z.string().nullable().optional(),
  }),
  leagueRoutes: z.array(
    z.object({
      leagueCode: z.enum(['nba', 'epl', 'lol']),
      channelId: z.string().min(1),
    })
  ),
  subscriptions: z.array(
    z.object({
      leagueCode: z.enum(['nba', 'epl', 'lol']),
      externalTeamId: z.string().min(1),
      canonicalName: z.string().min(1),
      addedById: z.string().optional(),
      addedByName: z.string().optional(),
    })
  ),
});

export type ConfigSnapshot = z.infer<typeof configSnapshotSchema>;

function formatDateYmd(date: Date): string {
  return date.toISOString().slice(0, 10);
}

export async function runDailyBackup(
  db: Database.Database,
  backupsDir: string,
  options: DailyBackupOptions = {}
): Promise<DailyBackupResult> {
  const retentionDays = Math.max(1, options.retentionDays ?? DEFAULT_RETENTION_DAYS);
  const now = (options.nowProvider ?? (() => new Date()))();

  fs.mkdirSync(backupsDir, { recursive: true });
  const fileName = `sport_reporter_${formatDateYmd(now)}.db`;
  const backupPath = path.join(backupsDir, fileName);

  await db.backup(backupPath);

  const cutoffMs = Date.parse(`${formatDateYmd(now)}T00:00:00Z`) - retentionDays * 86_400_000;
  const prunedFiles: string[] = [];

  for (const entry of fs.readdirSync(backupsDir)) {
    const match = DAILY_BACKUP_FILE_RE.exec(entry);
    if (!match || entry === fileName) {
      continue;
    }
    const fileDateMs = Date.parse(`${match[1]}T00:00:00Z`);
    if (!Number.isNaN(fileDateMs) && fileDateMs < cutoffMs) {
      const target = path.join(backupsDir, entry);
      fs.unlinkSync(target);
      prunedFiles.push(entry);
    }
  }

  options.logger?.info({ backupPath, prunedFiles }, 'Completed daily SQLite online backup');
  return { backupPath, prunedFiles };
}

export function exportConfigJson(
  settingsRepo: SettingsRepository,
  subRepo: SubscriptionRepository,
  guildId: string,
  now: Date = new Date()
): string {
  const settings = settingsRepo.getServerSettings(guildId);
  const routes = settingsRepo.getLeagueChannelRoutes(guildId);
  const subs = subRepo.listSubscriptions(guildId);

  const snapshot: ConfigSnapshot = {
    version: 1,
    exportedAt: now.toISOString(),
    guildId,
    settings: {
      defaultChannelId: settings?.defaultChannelId ?? null,
      healthChannelId: settings?.healthChannelId ?? null,
      newsChannelId: settings?.newsChannelId ?? null,
    },
    leagueRoutes: routes.map((r) => ({
      leagueCode: r.leagueCode,
      channelId: r.channelId,
    })),
    subscriptions: subs.map((s) => ({
      leagueCode: s.leagueCode,
      externalTeamId: s.externalTeamId,
      canonicalName: s.canonicalName,
      addedById: s.addedById,
      addedByName: s.addedByName,
    })),
  };

  return JSON.stringify(snapshot, null, 2);
}

export function importConfigJson(
  db: Database.Database,
  settingsRepo: SettingsRepository,
  subRepo: SubscriptionRepository,
  guildId: string,
  rawJson: string,
  actor: ConfigImportActor
): ConfigImportSummary {
  let parsedJson: unknown;
  try {
    parsedJson = JSON.parse(rawJson);
  } catch {
    throw new Error('Uploaded file is not valid JSON.');
  }

  const snapshot = configSnapshotSchema.parse(parsedJson);
  const nowIso = new Date().toISOString();

  const applyImport = db.transaction((): ConfigImportSummary => {
    db.prepare(
      `INSERT INTO server_settings (guild_id, default_channel_id, health_channel_id, news_channel_id, updated_by, updated_at)
       VALUES (?, ?, ?, ?, ?, ?)
       ON CONFLICT(guild_id) DO UPDATE SET
         default_channel_id = excluded.default_channel_id,
         health_channel_id = excluded.health_channel_id,
         news_channel_id = excluded.news_channel_id,
         updated_by = excluded.updated_by,
         updated_at = excluded.updated_at`
    ).run(
      guildId,
      snapshot.settings.defaultChannelId,
      snapshot.settings.healthChannelId,
      snapshot.settings.newsChannelId ?? null,
      actor.name,
      nowIso
    );

    db.prepare('DELETE FROM league_channel_routes WHERE guild_id = ?').run(guildId);

    const uniqueRoutes = new Map<LeagueCode, string>();
    for (const route of snapshot.leagueRoutes) {
      uniqueRoutes.set(route.leagueCode, route.channelId);
    }
    for (const [leagueCode, channelId] of uniqueRoutes.entries()) {
      settingsRepo.setLeagueChannelRoute(guildId, leagueCode, channelId, actor.name);
    }

    db.prepare('DELETE FROM subscriptions WHERE guild_id = ?').run(guildId);

    let restoredSubscriptions = 0;
    for (const sub of snapshot.subscriptions) {
      const result = subRepo.addSubscription({
        guildId,
        leagueCode: sub.leagueCode,
        externalTeamId: sub.externalTeamId,
        canonicalName: sub.canonicalName,
        addedById: sub.addedById ?? actor.id,
        addedByName: sub.addedByName ?? actor.name,
      });
      if (result.created) {
        restoredSubscriptions += 1;
      }
    }

    settingsRepo.recordAudit(
      guildId,
      actor.id,
      actor.name,
      'config_import',
      `Restored ${restoredSubscriptions} team(s) and ${uniqueRoutes.size} route(s)`
    );

    return {
      restoredRoutes: uniqueRoutes.size,
      restoredSubscriptions,
      defaultChannelId: snapshot.settings.defaultChannelId,
      healthChannelId: snapshot.settings.healthChannelId,
    };
  });

  return applyImport();
}
