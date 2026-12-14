import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { initDatabase } from '../src/db/database.js';
import { HealthRepository } from '../src/db/health.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  formatUptime,
  handleStatusCommand,
  type StatusCommandInteraction,
} from '../src/discord/commands/status.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('/bot-status slash command', () => {
  it('formats uptime across seconds, minutes, hours, and days', () => {
    expect(formatUptime(45_000)).toBe('45s');
    expect(formatUptime(5 * 60_000 + 12_000)).toBe('5m 12s');
    expect(formatUptime(2 * 3_600_000 + 15 * 60_000)).toBe('2h 15m 0s');
    expect(formatUptime(3 * 86_400_000 + 4 * 3_600_000)).toBe('3d 4h 0m 0s');
  });

  it('renders feed health, channel routes, subscriptions, and upcoming match windows', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    try {
      const settingsRepo = new SettingsRepository(db);
      const subRepo = new SubscriptionRepository(db);
      const healthRepo = new HealthRepository(db);
      const matchRepo = new MatchRepository(db);

      settingsRepo.setDefaultChannel('guild-1', 'chan-main', 'Justin');
      settingsRepo.setHealthChannel('guild-1', 'chan-health', 'Justin');

      subRepo.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'nba',
        externalTeamId: '13',
        canonicalName: 'Los Angeles Lakers',
        addedById: 'u1',
        addedByName: 'Justin',
      });
      subRepo.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'lol',
        externalTeamId: 't1',
        canonicalName: 'T1',
        addedById: 'u1',
        addedByName: 'Justin',
      });

      const now = new Date('2026-12-15T10:00:00Z');
      healthRepo.recordSuccess('espn-nba', new Date('2026-12-15T09:58:00Z'));
      healthRepo.recordFailure('lol-hybrid', 403, 'Riot x-api-key invalid', now);
      healthRepo.recordFailure('lol-hybrid', 403, 'Riot x-api-key invalid', now);

      matchRepo.upsertScheduledMatch({
        leagueCode: 'lol',
        source: 'lol-hybrid',
        externalMatchId: 'm-1',
        dedupKey: 'lol:gen_vs_t1:999',
        tournamentName: 'LCK — Week 1 (BO3)',
        homeTeamId: 't1',
        awayTeamId: 'geng',
        homeName: 'T1',
        awayName: 'Gen.G',
        scheduledStartUtc: '2026-12-15T11:30:00Z',
        status: 'SCHEDULED',
      });

      const replies: Array<{ content?: string; embeds?: EmbedBuilder[]; flags?: number }> = [];
      const interaction: StatusCommandInteraction = {
        guildId: 'guild-1',
        reply: vi.fn(async (payload) => {
          replies.push(payload);
        }),
      };

      await handleStatusCommand(interaction, {
        settingsRepo,
        subRepo,
        healthRepo,
        matchRepo,
        startedAtMs: Date.parse('2026-12-15T08:00:00Z'),
        nowProvider: () => now,
      });

      expect(replies).toHaveLength(1);
      const embed = replies[0]?.embeds?.[0]?.toJSON();
      expect(embed?.title).toBe('Sport Reporter — Bot Status');

      const fieldMap = new Map((embed?.fields ?? []).map((f) => [f.name, f.value]));
      expect(fieldMap.get('Uptime')).toBe('2h 0m 0s');
      expect(fieldMap.get('Tracked Teams')).toContain('2 total');
      expect(fieldMap.get('Configured Channels')).toContain('<#chan-main>');
      expect(fieldMap.get('Configured Channels')).toContain('<#chan-health>');
      expect(fieldMap.get('Upstream Feeds')).toContain('espn-nba');
      expect(fieldMap.get('Upstream Feeds')).toContain('Healthy');
      expect(fieldMap.get('Upstream Feeds')).toContain('espn-epl');
      expect(fieldMap.get('Upstream Feeds')).toContain('Waiting for first poll');
      expect(fieldMap.get('Upstream Feeds')).toContain('2 failure(s) (HTTP 403)');
      expect(fieldMap.get('Next Active Match Windows')).toContain('T1 vs Gen.G');
    } finally {
      db.close();
    }
  });
});
