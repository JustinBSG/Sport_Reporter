import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import type { CanonicalMatch, LeagueProvider, TrackedMatchRecord } from '../src/domain/types.js';
import { createLolHybridProvider } from '../src/providers/lol/lolHybridProvider.js';
import { buildLolDedupKey } from '../src/providers/lol/teamMapper.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Adaptive fast live LoL polling & Leaguepedia cooldown', () => {
  it('switches AdaptiveScheduler to fast-closing mode when a LoL series is IN_PROGRESS or FINAL_PENDING', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);

    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const now = new Date('2026-11-08T22:30:00Z');
    const dedupKey = buildLolDedupKey('blg', 't1', '2026-11-08T22:00:00Z');
    matchRepo.upsertScheduledMatch(
      {
        leagueCode: 'lol',
        source: 'lol-riot',
        externalMatchId: '115660540726095121',
        dedupKey,
        tournamentName: 'Worlds — Semifinals (BO5)',
        homeTeamId: 'blg',
        awayTeamId: 't1',
        homeName: 'Bilibili Gaming',
        awayName: 'T1',
        scheduledStartUtc: '2026-11-08T22:00:00Z',
        status: 'SCHEDULED',
      },
      'SCHEDULED'
    );

    const sender: EmbedSender = { sendEmbed: vi.fn(async () => 'msg-1') };
    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'));
    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [],
      evaluator,
      logger: createLogger('silent'),
      nowProvider: () => now,
    });

    // Scheduled before live -> normal mode
    expect(evaluator.hasFastPollMatch('guild-1', now)).toBe(false);
    expect(scheduler.getPollingMode()).toBe('normal');

    // Match goes live -> fast-closing 25s mode
    matchRepo.updateMatchState(dedupKey, 'IN_PROGRESS', 0, '{}', now.toISOString());
    expect(evaluator.hasLiveLolMatch('guild-1', now)).toBe(true);
    expect(evaluator.hasFastPollMatch('guild-1', now)).toBe(true);
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    // Final settle check -> stays fast-closing until confirmed
    matchRepo.updateMatchState(dedupKey, 'FINAL_PENDING', 1, '{}', now.toISOString());
    expect(evaluator.hasFastPollMatch('guild-1', now)).toBe(true);

    // Final sent -> drops back to normal 2.5m polling
    matchRepo.updateMatchState(dedupKey, 'FINAL_SENT', 2, '{}', now.toISOString());
    expect(evaluator.hasFastPollMatch('guild-1', now)).toBe(false);
    expect(scheduler.getPollingMode()).toBe('normal');

    db.close();
  });

  it('polls Riot on every 25s active tick while throttling Leaguepedia within the cooldown window', async () => {
    let clockMs = Date.parse('2026-11-08T22:30:00Z');
    const riotActive: CanonicalMatch = {
      leagueCode: 'lol',
      source: 'lol-riot',
      externalMatchId: '115660540726095121',
      dedupKey: 'lol:blg_vs_t1:83000',
      tournamentName: 'Worlds — Semifinals (BO5)',
      homeTeamId: 'blg',
      awayTeamId: 't1',
      homeName: 'Bilibili Gaming',
      awayName: 'T1',
      scheduledStartUtc: '2026-11-08T22:00:00Z',
      status: 'IN_PROGRESS',
    };
    const tracked: TrackedMatchRecord = {
      id: 1,
      ...riotActive,
      status: 'IN_PROGRESS',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-11-08T22:30:00Z',
    };

    const riotFetchActive = vi.fn(async () => [riotActive]);
    const lpFetchActive = vi.fn(async () => []);

    const makeStub = (fetchActiveMatches: LeagueProvider['fetchActiveMatches']): LeagueProvider => ({
      name: 'stub',
      leagueCode: 'lol',
      fetchSchedule: vi.fn(async () => []),
      fetchActiveMatches,
      fetchPreGameRoster: vi.fn(),
    });

    const hybrid = createLolHybridProvider({
      riotProvider: makeStub(riotFetchActive),
      leaguepediaProvider: makeStub(lpFetchActive),
      leaguepediaActivePollCooldownMs: 120_000,
      nowProvider: () => new Date(clockMs),
    });

    // t = 0s: both Riot and Leaguepedia polled
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetchActive).toHaveBeenCalledTimes(1);
    expect(lpFetchActive).toHaveBeenCalledTimes(1);

    // t = 25s & t = 50s: Riot polled, Leaguepedia skipped under 120s cooldown
    clockMs += 25_000;
    await hybrid.fetchActiveMatches([tracked]);
    clockMs += 25_000;
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetchActive).toHaveBeenCalledTimes(3);
    expect(lpFetchActive).toHaveBeenCalledTimes(1);

    // t = 125s: cooldown expired -> Leaguepedia polled again
    clockMs += 75_000;
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetchActive).toHaveBeenCalledTimes(4);
    expect(lpFetchActive).toHaveBeenCalledTimes(2);

    clockMs += 25_000;
    riotFetchActive.mockRejectedValueOnce(new Error('offline'));
    await hybrid.fetchActiveMatches([tracked]);
    expect(riotFetchActive).toHaveBeenCalledTimes(5);
    expect(lpFetchActive).toHaveBeenCalledTimes(3);
    expect(hybrid.getConsecutiveRiotFailures()).toBe(1);
  });
});
