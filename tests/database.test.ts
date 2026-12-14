import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { loadEnv } from '../src/config/env.js';
import { initDatabase } from '../src/db/database.js';
import { SettingsRepository } from '../src/db/repositories.js';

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
});
