import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { HealthRepository } from '../src/db/health.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleStatusCommand,
  type StatusCommandInteraction,
} from '../src/discord/commands/status.js';
import type { CanonicalMatch, LeagueProvider } from '../src/domain/types.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Feature 11: NBA Q4/OT 25s adaptive fast-closing polling', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('switches AdaptiveScheduler from normal (2.5m) to fast-closing (25s) during Q4/OT and resets after FINAL_SENT', async () => {
    vi.useFakeTimers();
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });

    try {
      const settingsRepo = new SettingsRepository(db);
      const subRepo = new SubscriptionRepository(db);
      const matchRepo = new MatchRepository(db);
      const healthRepo = new HealthRepository(db);

      subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
      settingsRepo.setDefaultChannel('guild-1', 'chan-nba', 'Justin');
      subRepo.addSubscription({
        guildId: 'guild-1',
        leagueCode: 'nba',
        externalTeamId: '13',
        canonicalName: 'Los Angeles Lakers',
        addedById: 'u1',
        addedByName: 'Justin',
      });

      const now = new Date('2026-12-15T04:45:00Z');
      vi.setSystemTime(now);

      const base: CanonicalMatch = {
        leagueCode: 'nba',
        source: 'espn-nba',
        externalMatchId: '401910114',
        dedupKey: 'nba:401910114',
        tournamentName: 'NBA',
        homeTeamId: '13',
        awayTeamId: '3',
        homeName: 'Los Angeles Lakers',
        awayName: 'New Orleans Pelicans',
        scheduledStartUtc: '2026-12-15T03:00:00Z',
        status: 'IN_PROGRESS',
        period: 3,
        displayClock: '1:45',
        statusDetailName: 'STATUS_IN_PROGRESS',
      };

      let currentMatch: CanonicalMatch = { ...base };
      const fetchActiveMatches = vi.fn(async () => [currentMatch]);
      const provider: LeagueProvider = {
        name: 'espn-nba',
        leagueCode: 'nba',
        fetchSchedule: vi.fn(async () => [currentMatch]),
        fetchActiveMatches,
        fetchPreGameRoster: vi.fn(async () => ({
          quality: 'unavailable',
          home: { teamId: '13', teamName: 'Los Angeles Lakers', players: [] },
          away: { teamId: '3', teamName: 'New Orleans Pelicans', players: [] },
        })),
      };

      const sender: EmbedSender = { sendEmbed: vi.fn(async () => 'msg-1') };
      const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'));
      const scheduler = new AdaptiveScheduler({
        guildId: 'guild-1',
        providers: [provider],
        evaluator,
        logger: createLogger('silent'),
        activePollIntervalMs: 150_000,
        fastPollIntervalMs: 25_000,
      });

      await evaluator.syncSchedule(provider, 7, now);

      // Q3 stays in normal 2.5m mode
      await evaluator.evaluateActiveMatches('guild-1', provider, now);
      expect(evaluator.hasClosingNbaMatch('guild-1', now)).toBe(false);
      expect(scheduler.getPollingMode()).toBe('normal');

      // Transition to Q4 -> fast-closing 25s mode
      currentMatch = { ...base, period: 4, displayClock: '08:12' };
      await evaluator.evaluateActiveMatches('guild-1', provider, now);
      expect(evaluator.hasClosingNbaMatch('guild-1', now)).toBe(true);
      expect(scheduler.getPollingMode()).toBe('fast-closing');

      // Check /bot-status renders fast-closing mode
      const replies: Array<{ embeds?: EmbedBuilder[] }> = [];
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
        startedAtMs: now.getTime() - 60_000,
        getPollingMode: () => scheduler.getPollingMode(),
        nowProvider: () => now,
      });
      const fieldMap = new Map(
        (replies[0]?.embeds?.[0]?.toJSON().fields ?? []).map((f) => [f.name, f.value])
      );
      expect(fieldMap.get('Polling Mode')).toBe(
        "⚡ Fast-Closing / Live (25s — NBA Q4/OT, EPL 75'+, Live LoL/Valorant/CS2)"
      );

      // Start scheduler while Q4 is active and advance 25s -> triggers another poll automatically
      const callsBeforeStart = fetchActiveMatches.mock.calls.length;
      scheduler.start();
      await vi.advanceTimersByTimeAsync(100);
      expect(fetchActiveMatches.mock.calls.length).toBe(callsBeforeStart + 1);

      await vi.advanceTimersByTimeAsync(25_000);
      expect(fetchActiveMatches.mock.calls.length).toBe(callsBeforeStart + 2);

      // Final 2 polls complete the game and exit fast-closing mode
      currentMatch = {
        ...base,
        status: 'FINAL',
        period: 4,
        statusDetailName: 'STATUS_FINAL',
        result: {
          homeScore: 111,
          awayScore: 103,
          winnerTeamId: '13',
          winnerName: 'Los Angeles Lakers',
          isDraw: false,
        },
      };
      await evaluator.evaluateActiveMatches('guild-1', provider, now);
      expect(scheduler.getPollingMode()).toBe('fast-closing'); // FINAL_PENDING still fast
      await evaluator.evaluateActiveMatches('guild-1', provider, now);
      expect(scheduler.getPollingMode()).toBe('normal'); // FINAL_SENT returns to normal

      scheduler.stop();
    } finally {
      db.close();
    }
  });
});
