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
import { createValorantHybridProvider } from '../src/providers/valorant/valorantHybridProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Valorant adaptive 25s fast live polling & VLR 120s cooldown', () => {
  it('switches AdaptiveScheduler from normal to fast-closing on live Valorant match and back after FINAL_SENT', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);

    subRepo.addSubscription({
      guildId: 'g1',
      leagueCode: 'valorant',
      externalTeamId: 'prx',
      canonicalName: 'Paper Rex',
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
      leagueCode: 'valorant',
      source: 'valorant-riot',
      externalMatchId: 'val-1',
      dedupKey: 'valorant:lev_vs_prx:83000',
      tournamentName: 'Masters London',
      homeTeamId: 'prx',
      awayTeamId: 'lev',
      homeName: 'Paper Rex',
      awayName: 'Leviatán Esports',
      scheduledStartUtc: '2026-06-20T13:00:00Z',
      status: 'SCHEDULED',
    };

    matchRepo.upsertScheduledMatch(match, 'SCHEDULED');
    expect(evaluator.hasLiveValorantMatch('g1')).toBe(false);
    expect(scheduler.getPollingMode()).toBe('normal');

    matchRepo.updateMatchState(match.dedupKey, 'IN_PROGRESS', 0, '{}', '2026-06-20T13:05:00Z');
    expect(evaluator.hasLiveValorantMatch('g1')).toBe(true);
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    matchRepo.updateMatchState(match.dedupKey, 'FINAL_SENT', 2, '{}', '2026-06-20T15:00:00Z');
    expect(evaluator.hasLiveValorantMatch('g1')).toBe(false);
    expect(scheduler.getPollingMode()).toBe('normal');

    db.close();
  });

  it('throttles VLR active-match polling to 120s cooldown while Riot polls every 25s, and bypasses cooldown on Riot failover', async () => {
    let nowMs = Date.parse('2026-06-20T13:00:00Z');
    let failRiot = false;
    const sampleMatch: CanonicalMatch = {
      leagueCode: 'valorant',
      source: 'valorant-riot',
      externalMatchId: 'val-1',
      dedupKey: 'valorant:lev_vs_prx:83000',
      tournamentName: 'Masters London',
      homeTeamId: 'prx',
      awayTeamId: 'lev',
      homeName: 'Paper Rex',
      awayName: 'Leviatán Esports',
      scheduledStartUtc: '2026-06-20T13:00:00Z',
      status: 'IN_PROGRESS',
    };
    const tracked: TrackedMatchRecord = {
      ...sampleMatch,
      id: 1,
      status: 'IN_PROGRESS',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-06-20T13:00:00Z',
    };

    const riotFetch = vi.fn(async () => {
      if (failRiot) throw new Error('Riot 503');
      return [sampleMatch];
    });
    const vlrFetch = vi.fn(async () => [{ ...sampleMatch, source: 'valorant-vlr' }]);

    const riotProvider: LeagueProvider = {
      name: 'valorant-riot',
      leagueCode: 'valorant',
      fetchSchedule: async () => [],
      fetchActiveMatches: riotFetch,
      fetchPreGameRoster: async () => ({
        quality: 'unavailable',
        home: { teamId: 'prx', teamName: 'Paper Rex', players: [] },
        away: { teamId: 'lev', teamName: 'Leviatán Esports', players: [] },
      }),
    };
    const vlrProvider: LeagueProvider = {
      name: 'valorant-vlr',
      leagueCode: 'valorant',
      fetchSchedule: async () => [],
      fetchActiveMatches: vlrFetch,
      fetchPreGameRoster: riotProvider.fetchPreGameRoster,
    };

    const hybrid = createValorantHybridProvider({
      riotProvider,
      vlrProvider,
      logger: createLogger('silent'),
      failoverThreshold: 3,
      vlrActivePollCooldownMs: 120_000,
      nowProvider: () => new Date(nowMs),
    });

    // t=0s: both Riot and VLR called
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetch).toHaveBeenCalledTimes(1);
    expect(vlrFetch).toHaveBeenCalledTimes(1);

    // t=25s: Riot called, VLR skipped due to 120s cooldown
    nowMs += 25_000;
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetch).toHaveBeenCalledTimes(2);
    expect(vlrFetch).toHaveBeenCalledTimes(1);

    // t=125s: cooldown expired -> VLR called again
    nowMs += 100_000;
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetch).toHaveBeenCalledTimes(3);
    expect(vlrFetch).toHaveBeenCalledTimes(2);

    // t=135s: Riot fails inside cooldown -> cooldown bypassed immediately for VLR fallback
    nowMs += 10_000;
    failRiot = true;
    await hybrid.fetchActiveMatches([tracked]);
    expect(vlrFetch).toHaveBeenCalledTimes(3);
  });
});
