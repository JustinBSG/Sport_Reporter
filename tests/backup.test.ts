import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import Database from 'better-sqlite3';
import { afterEach, describe, expect, it } from 'vitest';
import { exportConfigJson, importConfigJson, runDailyBackup } from '../src/db/backup.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('SQLite online backup and portable config export/import', () => {
  const tempDirs: string[] = [];

  afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  function makeTempDir(): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sport-reporter-backup-'));
    tempDirs.push(dir);
    return dir;
  }

  it('writes daily online SQLite backup and prunes snapshots older than 7 days', async () => {
    const dir = makeTempDir();
    const dbPath = path.join(dir, 'sport_reporter.db');
    const backupsDir = path.join(dir, 'backups');

    const db = await initDatabase({
      dbPath,
      migrationsDir: MIGRATIONS_DIR,
      backupsDir,
    });

    try {
      const settingsRepo = new SettingsRepository(db);
      settingsRepo.setDefaultChannel('guild-1', 'chan-main', 'Justin');

      fs.mkdirSync(backupsDir, { recursive: true });
      fs.writeFileSync(path.join(backupsDir, 'sport_reporter_2026-12-01.db'), 'old-backup');
      fs.writeFileSync(path.join(backupsDir, 'sport_reporter_2026-12-10.db'), 'recent-backup');
      fs.writeFileSync(path.join(backupsDir, 'notes.txt'), 'keep-me');

      const result = await runDailyBackup(db, backupsDir, {
        retentionDays: 7,
        nowProvider: () => new Date('2026-12-15T04:00:00Z'),
      });

      expect(path.basename(result.backupPath)).toBe('sport_reporter_2026-12-15.db');
      expect(fs.existsSync(result.backupPath)).toBe(true);
      expect(result.prunedFiles).toEqual(['sport_reporter_2026-12-01.db']);
      expect(fs.existsSync(path.join(backupsDir, 'sport_reporter_2026-12-01.db'))).toBe(false);
      expect(fs.existsSync(path.join(backupsDir, 'sport_reporter_2026-12-10.db'))).toBe(true);
      expect(fs.existsSync(path.join(backupsDir, 'notes.txt'))).toBe(true);

      const snapshotDb = new Database(result.backupPath, { readonly: true });
      try {
        const snapshotRepo = new SettingsRepository(snapshotDb);
        expect(snapshotRepo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-main');
      } finally {
        snapshotDb.close();
      }
    } finally {
      db.close();
    }
  });

  it('round-trips settings, league routes, and subscriptions cleanly and rejects malformed JSON atomically', async () => {
    const db1 = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const db2 = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });

    try {
      const settings1 = new SettingsRepository(db1);
      const subs1 = new SubscriptionRepository(db1);

      settings1.setDefaultChannel('guild-1', 'chan-default', 'Justin');
      settings1.setHealthChannel('guild-1', 'chan-health', 'Justin');
      settings1.setLeagueChannelRoute('guild-1', 'nba', 'chan-nba', 'Justin');
      subs1.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'lol',
        externalTeamId: 't1',
        canonicalName: 'T1',
        addedById: 'u1',
        addedByName: 'Justin',
      });
      subs1.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'nba',
        externalTeamId: '13',
        canonicalName: 'Los Angeles Lakers',
        addedById: 'u2',
        addedByName: 'Alex',
      });

      const exported = exportConfigJson(
        settings1,
        subs1,
        'guild-1',
        new Date('2026-12-15T04:00:00Z')
      );

      // Seed db2 with old state that should be replaced on import
      const settings2 = new SettingsRepository(db2);
      const subs2 = new SubscriptionRepository(db2);
      settings2.setDefaultChannel('guild-1', 'old-chan', 'OldUser');
      subs2.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'epl',
        externalTeamId: '359',
        canonicalName: 'Arsenal',
        addedById: 'u9',
        addedByName: 'OldUser',
      });

      const summary = importConfigJson(db2, settings2, subs2, 'guild-1', exported, {
        id: 'u1',
        name: 'Justin',
      });

      expect(summary).toEqual({
        restoredRoutes: 1,
        restoredSubscriptions: 2,
        defaultChannelId: 'chan-default',
        healthChannelId: 'chan-health',
      });

      expect(settings2.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-default');
      expect(settings2.getServerSettings('guild-1')?.healthChannelId).toBe('chan-health');
      expect(settings2.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-nba');
      expect(settings2.resolveChannelForLeague('guild-1', 'lol')).toBe('chan-default');
      expect(subs2.listSubscriptions('guild-1').map((s) => s.canonicalName)).toEqual([
        'T1',
        'Los Angeles Lakers',
      ]);

      // Invalid payload rejects cleanly without overwriting db2
      expect(() =>
        importConfigJson(
          db2,
          settings2,
          subs2,
          'guild-1',
          JSON.stringify({ version: 99, bad: true }),
          { id: 'u1', name: 'Justin' }
        )
      ).toThrow();

      expect(subs2.listSubscriptions('guild-1')).toHaveLength(2);
      expect(settings2.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-default');
    } finally {
      db1.close();
      db2.close();
    }
  });
});
