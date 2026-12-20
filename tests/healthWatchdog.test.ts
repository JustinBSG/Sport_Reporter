import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { HealthWatchdog, type AlertDispatcher } from '../src/core/healthWatchdog.js';
import { createLogger } from '../src/core/logger.js';
import { initDatabase } from '../src/db/database.js';
import { HealthRepository } from '../src/db/health.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { HttpFetchError } from '../src/providers/http.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('HealthWatchdog and HealthRepository', () => {
  it('alerts configured health channel after 3 consecutive failures, enforces 12h cooldown, and resets on recovery', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    try {
      const healthRepo = new HealthRepository(db);
      const settingsRepo = new SettingsRepository(db);
      settingsRepo.setHealthChannel('guild-1', 'chan-health', 'Justin');

      const sendEmbed = vi.fn(async () => 'alert-1');
      const sendOwnerDm = vi.fn(async () => 'dm-1');
      const dispatcher: AlertDispatcher = { sendEmbed, sendOwnerDm };

      let currentMs = Date.parse('2026-12-15T00:00:00Z');
      const watchdog = new HealthWatchdog({
        guildId: 'guild-1',
        ownerDiscordId: 'owner-1',
        healthRepo,
        settingsRepo,
        dispatcher,
        logger: createLogger('silent'),
        nowProvider: () => new Date(currentMs),
      });

      const genericErr = new Error('Timeout parsing ESPN payload');

      // Failures 1 & 2 do not alert yet
      await expect(watchdog.recordFailure('espn-nba', genericErr)).resolves.toBe(false);
      await expect(watchdog.recordFailure('espn-nba', genericErr)).resolves.toBe(false);
      expect(sendEmbed).not.toHaveBeenCalled();

      // Failure 3 triggers health alert
      await expect(watchdog.recordFailure('espn-nba', genericErr)).resolves.toBe(true);
      expect(sendEmbed).toHaveBeenCalledTimes(1);
      expect(sendEmbed).toHaveBeenCalledWith('chan-health', expect.any(Object), { silent: true });
      expect(sendOwnerDm).not.toHaveBeenCalled();

      // Failure 4 within 12h cooldown is suppressed
      currentMs += 2 * 60 * 60 * 1000;
      await expect(watchdog.recordFailure('espn-nba', genericErr)).resolves.toBe(false);
      expect(sendEmbed).toHaveBeenCalledTimes(1);

      // Failure after 12h cooldown alerts again
      currentMs += 11 * 60 * 60 * 1000;
      await expect(watchdog.recordFailure('espn-nba', genericErr)).resolves.toBe(true);
      expect(sendEmbed).toHaveBeenCalledTimes(2);

      // Recovery resets consecutiveFailures and clears error state
      watchdog.recordSuccess('espn-nba');
      const record = healthRepo.getProviderHealth('espn-nba');
      expect(record?.consecutiveFailures).toBe(0);
      expect(record?.lastHttpStatus).toBeNull();
      expect(record?.lastErrorSnippet).toBeNull();
    } finally {
      db.close();
    }
  });

  it('alerts on 401/403/429 burst at 2 failures and falls back to owner DM when health channel is absent or failing', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    try {
      const healthRepo = new HealthRepository(db);
      const settingsRepo = new SettingsRepository(db);

      const sendEmbed = vi.fn(async () => {
        throw new Error('Missing channel permissions');
      });
      const sendOwnerDm = vi.fn(async () => 'dm-99');
      const dispatcher: AlertDispatcher = { sendEmbed, sendOwnerDm };

      const watchdog = new HealthWatchdog({
        guildId: 'guild-1',
        ownerDiscordId: 'owner-1',
        healthRepo,
        settingsRepo,
        dispatcher,
        logger: createLogger('silent'),
        nowProvider: () => new Date('2026-12-15T01:00:00Z'),
      });

      const authErr = new HttpFetchError(
        'HTTP 403 fetching Riot schedule',
        403,
        'https://esports-api.lolesports.com/persisted/gw/getLeagues',
        'Forbidden: invalid x-api-key'
      );

      // 1st 403 does not alert
      await expect(watchdog.recordFailure('lol-hybrid', authErr)).resolves.toBe(false);
      // 2nd consecutive 403 triggers urgent burst alert -> falls back to owner DM
      await expect(watchdog.recordFailure('lol-hybrid', authErr)).resolves.toBe(true);
      expect(sendOwnerDm).toHaveBeenCalledTimes(1);
      expect(sendOwnerDm).toHaveBeenCalledWith('owner-1', expect.any(Object));

      // Channel set later still falls back to DM if channel send throws
      settingsRepo.setHealthChannel('guild-1', 'broken-chan', 'Justin');
      const watchdog2 = new HealthWatchdog({
        guildId: 'guild-1',
        ownerDiscordId: 'owner-1',
        healthRepo,
        settingsRepo,
        dispatcher,
        logger: createLogger('silent'),
        alertCooldownMs: 0,
        nowProvider: () => new Date('2026-12-15T01:05:00Z'),
      });

      await expect(watchdog2.recordFailure('lol-hybrid', authErr)).resolves.toBe(true);
      expect(sendEmbed).toHaveBeenCalledWith('broken-chan', expect.any(Object), { silent: true });
      expect(sendOwnerDm).toHaveBeenCalledTimes(2);
    } finally {
      db.close();
    }
  });

  it('includes Not Found / Gone hint after 3 consecutive HTTP 404 failures', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    try {
      const healthRepo = new HealthRepository(db);
      const settingsRepo = new SettingsRepository(db);
      settingsRepo.setHealthChannel('guild-1', 'chan-health', 'Justin');

      const sendEmbed = vi.fn(async () => 'alert-404');
      const dispatcher: AlertDispatcher = { sendEmbed, sendOwnerDm: vi.fn(async () => null) };

      const watchdog = new HealthWatchdog({
        guildId: 'guild-1',
        healthRepo,
        settingsRepo,
        dispatcher,
        logger: createLogger('silent'),
        nowProvider: () => new Date('2026-12-21T00:00:00Z'),
      });

      const notFoundErr = new HttpFetchError(
        'HTTP 404 fetching https://example.com/feed.rss',
        404,
        'https://example.com/feed.rss',
        'Not Found'
      );

      await expect(watchdog.recordFailure('lol-google-news-rss', notFoundErr)).resolves.toBe(false);
      await expect(watchdog.recordFailure('lol-google-news-rss', notFoundErr)).resolves.toBe(false);
      await expect(watchdog.recordFailure('lol-google-news-rss', notFoundErr)).resolves.toBe(true);

      const calls = sendEmbed.mock.calls as unknown[][];
      const sentEmbed = calls[0]?.[1] as { toJSON: () => { fields?: Array<{ value: string }> } };
      expect(sentEmbed.toJSON().fields?.some((f) => f.value.includes('Not Found / Gone'))).toBe(true);
    } finally {
      db.close();
    }
  });
});
