import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { loadEnv } from '../src/config/env.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('env config loader', () => {
  it('validates required Discord variables and applies development DATA_DIR default', () => {
    const config = loadEnv({
      DISCORD_BOT_TOKEN: 'token-123',
      DISCORD_CLIENT_ID: '111111',
      DISCORD_GUILD_ID: '222222',
    });

    expect(config.discordBotToken).toBe('token-123');
    expect(config.discordClientId).toBe('111111');
    expect(config.discordGuildId).toBe('222222');
    expect(config.logLevel).toBe('info');
    expect(config.dbPath.endsWith(path.join('data', 'sport_reporter.db'))).toBe(true);
  });

  it('throws a clear message when required variables are missing', () => {
    expect(() => loadEnv({})).toThrow(/DISCORD_BOT_TOKEN/);
  });

  it('defaults DATA_DIR to RAILWAY_VOLUME_MOUNT_PATH when unset even without NODE_ENV=production', () => {
    const config = loadEnv({
      DISCORD_BOT_TOKEN: 'token-123',
      DISCORD_CLIENT_ID: '111111',
      DISCORD_GUILD_ID: '222222',
      RAILWAY_VOLUME_MOUNT_PATH: '/data',
    });

    expect(config.dataDir).toBe(path.resolve('/data'));
    expect(config.dbPath).toBe(path.join(path.resolve('/data'), 'sport_reporter.db'));
    expect(config.backupsDir).toBe(path.join(path.resolve('/data'), 'backups'));
    expect(config.dataDirWarning).toBeUndefined();
  });

  it('overrides out-of-volume DATA_DIR values on Railway (including prefix collisions) with a warning', () => {
    for (const badDataDir of ['./data', '/app/data', '/data2']) {
      const config = loadEnv({
        DISCORD_BOT_TOKEN: 'token-123',
        DISCORD_CLIENT_ID: '111111',
        DISCORD_GUILD_ID: '222222',
        RAILWAY_VOLUME_MOUNT_PATH: '/data',
        DATA_DIR: badDataDir,
      });

      expect(config.dataDir).toBe(path.resolve('/data'));
      expect(config.dataDirWarning).toContain('RAILWAY_VOLUME_MOUNT_PATH');
    }
  });

  it('keeps DATA_DIR values inside RAILWAY_VOLUME_MOUNT_PATH without warning', () => {
    for (const validDataDir of ['/data', '/data/custom']) {
      const config = loadEnv({
        DISCORD_BOT_TOKEN: 'token-123',
        DISCORD_CLIENT_ID: '111111',
        DISCORD_GUILD_ID: '222222',
        RAILWAY_VOLUME_MOUNT_PATH: '/data',
        DATA_DIR: validDataDir,
      });

      expect(config.dataDir).toBe(path.resolve(validDataDir));
      expect(config.dataDirWarning).toBeUndefined();
    }
  });
});

describe('SQLite migrations and SettingsRepository', () => {
  const tempDirs: string[] = [];

  afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('applies migrations idempotently and resolves default vs per-league channels', async () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sport-reporter-db-'));
    tempDirs.push(tmpDir);
    const dbPath = path.join(tmpDir, 'sport_reporter.db');
    const backupsDir = path.join(tmpDir, 'backups');

    const db = await initDatabase({ dbPath, migrationsDir: MIGRATIONS_DIR, backupsDir });
    const repo = new SettingsRepository(db);

    expect(repo.getServerSettings('guild-1')).toBeNull();
    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBeNull();

    repo.setDefaultChannel('guild-1', 'chan-default', 'Justin');
    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-default');
    expect(repo.resolveChannelForLeague('guild-1', 'lol')).toBe('chan-default');

    repo.setLeagueChannelRoute('guild-1', 'nba', 'chan-nba', 'Justin');
    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-nba');
    expect(repo.resolveChannelForLeague('guild-1', 'epl')).toBe('chan-default');

    expect(repo.deleteLeagueChannelRoute('guild-1', 'nba')).toBe(true);
    expect(repo.deleteLeagueChannelRoute('guild-1', 'nba')).toBe(false);
    expect(repo.resolveChannelForLeague('guild-1', 'nba')).toBe('chan-default');

    repo.recordAudit('guild-1', 'user-1', 'Justin', 'channel_set', 'Default channel -> chan-default');
    const audit = repo.listRecentAudit('guild-1');
    expect(audit).toHaveLength(1);
    expect(audit[0]?.action).toBe('channel_set');

    db.close();

    // Re-open existing DB and verify persistence + idempotent migrations
    const reopened = await initDatabase({ dbPath, migrationsDir: MIGRATIONS_DIR, backupsDir });
    const reopenedRepo = new SettingsRepository(reopened);
    expect(reopenedRepo.getServerSettings('guild-1')?.defaultChannelId).toBe('chan-default');
    reopened.close();
  });

  it('creates a pre-migration backup snapshot when a new migration is applied to an existing DB', async () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sport-reporter-mig-'));
    tempDirs.push(tmpDir);
    const dbPath = path.join(tmpDir, 'sport_reporter.db');
    const backupsDir = path.join(tmpDir, 'backups');
    const customMigrationsDir = path.join(tmpDir, 'migrations');
    fs.mkdirSync(customMigrationsDir, { recursive: true });
    fs.copyFileSync(
      path.join(MIGRATIONS_DIR, '001_init.sql'),
      path.join(customMigrationsDir, '001_init.sql')
    );

    const db1 = await initDatabase({ dbPath, migrationsDir: customMigrationsDir, backupsDir });
    db1.close();

    fs.writeFileSync(
      path.join(customMigrationsDir, '002_noop.sql'),
      'CREATE TABLE IF NOT EXISTS _test_noop (id INTEGER PRIMARY KEY);'
    );

    const db2 = await initDatabase({ dbPath, migrationsDir: customMigrationsDir, backupsDir });
    db2.close();

    const backupFiles = fs.readdirSync(backupsDir);
    expect(backupFiles.some((f) => f.startsWith('pre_migration_002_noop_'))).toBe(true);
  });

  it('persists tracked team subscriptions across WAL checkpoint, close, and reopen', async () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sport-reporter-subs-'));
    tempDirs.push(tmpDir);
    const dbPath = path.join(tmpDir, 'sport_reporter.db');
    const backupsDir = path.join(tmpDir, 'backups');

    const db1 = await initDatabase({ dbPath, migrationsDir: MIGRATIONS_DIR, backupsDir });
    const subRepo1 = new SubscriptionRepository(db1);
    subRepo1.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '13',
      canonicalName: 'Los Angeles Lakers',
      addedById: 'u1',
      addedByName: 'Justin',
    });
    db1.pragma('wal_checkpoint(TRUNCATE)');
    db1.close();

    const db2 = await initDatabase({ dbPath, migrationsDir: MIGRATIONS_DIR, backupsDir });
    const subRepo2 = new SubscriptionRepository(db2);
    const subs = subRepo2.listSubscriptions('guild-1');
    expect(subs).toHaveLength(1);
    expect(subs[0]?.canonicalName).toBe('Los Angeles Lakers');
    db2.close();
  });
});
