import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import type { CanonicalMatch, LeagueProvider, TrackedMatchRecord } from '../src/domain/types.js';
import { createCs2HybridProvider } from '../src/providers/cs2/cs2HybridProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('CS2 adaptive 25s fast live polling & Liquipedia 120s cooldown', () => {
  it('switches AdaptiveScheduler from normal to fast-closing on live CS2 match and back after FINAL_SENT', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);

    subRepo.addSubscription({
      guildId: 'g1',
      leagueCode: 'cs2',
      externalTeamId: 'navi',
      canonicalName: 'Natus Vincere',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const logger = createLogger('silent');
    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, { sendEmbed: async () => null }, logger);
    const scheduler = new AdaptiveScheduler({
      guildId: 'g1',
      providers: [],
      evaluator,
      logger,
    });

    const match: CanonicalMatch = {
      leagueCode: 'cs2',
      source: 'cs2-dust2',
      externalMatchId: 'dust2:2400796',
      dedupKey: 'cs2:furia_vs_navi:83200',
      tournamentName: 'PGL Major Singapore 2026',
      homeTeamId: 'navi',
      awayTeamId: 'furia',
      homeName: 'Natus Vincere',
      awayName: 'FURIA',
      scheduledStartUtc: '2026-12-13T10:45:00Z',
      status: 'SCHEDULED',
    };

    matchRepo.upsertScheduledMatch(match, 'SCHEDULED');
    expect(evaluator.hasLiveCs2Match('g1')).toBe(false);
    expect(scheduler.getPollingMode()).toBe('normal');

    matchRepo.updateMatchState(match.dedupKey, 'IN_PROGRESS', 0, '{}', '2026-12-13T10:50:00Z');
    expect(evaluator.hasLiveCs2Match('g1')).toBe(true);
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    matchRepo.updateMatchState(match.dedupKey, 'FINAL_PENDING', 1, '{}', '2026-12-13T13:30:00Z');
    expect(evaluator.hasLiveCs2Match('g1')).toBe(true);
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    matchRepo.updateMatchState(match.dedupKey, 'FINAL_SENT', 2, '{}', '2026-12-13T13:31:00Z');
    expect(evaluator.hasLiveCs2Match('g1')).toBe(false);
    expect(scheduler.getPollingMode()).toBe('normal');

    db.close();
  });

  it('throttles Liquipedia active-match polling to 120s cooldown while Dust2.us polls every 25s, and bypasses cooldown on Dust2 failure', async () => {
    let nowMs = Date.parse('2026-12-13T11:00:00Z');
    let failDust2 = false;
    const sampleMatch: CanonicalMatch = {
      leagueCode: 'cs2',
      source: 'cs2-dust2',
      externalMatchId: 'dust2:2400796',
      dedupKey: 'cs2:furia_vs_navi:83200',
      tournamentName: 'PGL Major Singapore 2026',
      homeTeamId: 'navi',
      awayTeamId: 'furia',
      homeName: 'Natus Vincere',
      awayName: 'FURIA',
      scheduledStartUtc: '2026-12-13T10:45:00Z',
      status: 'IN_PROGRESS',
    };
    const tracked: TrackedMatchRecord = {
      ...sampleMatch,
      id: 1,
      status: 'IN_PROGRESS',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-13T11:00:00Z',
    };

    const dust2Fetch = vi.fn(async () => {
      if (failDust2) throw new Error('Dust2 503');
      return [sampleMatch];
    });
    const lpFetch = vi.fn(async () => [{ ...sampleMatch, source: 'cs2-liquipedia' }]);

    const dust2Provider: LeagueProvider = {
      name: 'cs2-dust2',
      leagueCode: 'cs2',
      fetchSchedule: async () => [],
      fetchActiveMatches: dust2Fetch,
      fetchPreGameRoster: async () => ({
        quality: 'unavailable',
        home: { teamId: 'navi', teamName: 'Natus Vincere', players: [] },
        away: { teamId: 'furia', teamName: 'FURIA', players: [] },
      }),
    };
    const lpProvider: LeagueProvider = {
      name: 'cs2-liquipedia',
      leagueCode: 'cs2',
      fetchSchedule: async () => [],
      fetchActiveMatches: lpFetch,
      fetchPreGameRoster: dust2Provider.fetchPreGameRoster,
    };

    const hybrid = createCs2HybridProvider({
      dust2Provider,
      liquipediaProvider: lpProvider,
      logger: createLogger('silent'),
      failoverThreshold: 3,
      liquipediaActivePollCooldownMs: 120_000,
      nowProvider: () => new Date(nowMs),
    });

    // t=0s: both Dust2 and Liquipedia called
    await hybrid.fetchActiveMatches([tracked]);
    expect(dust2Fetch).toHaveBeenCalledTimes(1);
    expect(lpFetch).toHaveBeenCalledTimes(1);

    // t=25s: Dust2 called, Liquipedia skipped due to 120s cooldown
    nowMs += 25_000;
    await hybrid.fetchActiveMatches([tracked]);
    expect(dust2Fetch).toHaveBeenCalledTimes(2);
    expect(lpFetch).toHaveBeenCalledTimes(1);

    // t=125s: cooldown expired -> Liquipedia called again
    nowMs += 100_000;
    await hybrid.fetchActiveMatches([tracked]);
    expect(dust2Fetch).toHaveBeenCalledTimes(3);
    expect(lpFetch).toHaveBeenCalledTimes(2);

    // t=135s: Dust2 fails inside cooldown -> cooldown bypassed immediately for Liquipedia fallback
    nowMs += 10_000;
    failDust2 = true;
    await hybrid.fetchActiveMatches([tracked]);
    expect(lpFetch).toHaveBeenCalledTimes(3);
  });
});
