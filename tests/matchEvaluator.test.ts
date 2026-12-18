import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
} from '../src/domain/types.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

async function createHarness() {
  const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
  const settingsRepo = new SettingsRepository(db);
  const subRepo = new SubscriptionRepository(db);
  const matchRepo = new MatchRepository(db);
  subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
  settingsRepo.setDefaultChannel('guild-1', 'chan-sports', 'Justin');

  const sent: Array<{ channelId: string; title: string; description: string }> = [];
  const sender: EmbedSender = {
    sendEmbed: vi.fn(async (channelId, embed) => {
      const json = embed.toJSON();
      sent.push({
        channelId,
        title: json.title ?? '',
        description: json.description ?? '',
      });
      return `msg-${sent.length}`;
    }),
  };

  const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'));
  return { db, settingsRepo, subRepo, matchRepo, sent, sender, evaluator };
}

function makeNbaMatch(overrides: Partial<CanonicalMatch> = {}): CanonicalMatch {
  return {
    leagueCode: 'nba',
    source: 'espn-nba',
    externalMatchId: '401910104',
    dedupKey: 'nba:401910104',
    tournamentName: 'NBA',
    homeTeamId: '13',
    awayTeamId: '2',
    homeName: 'Los Angeles Lakers',
    awayName: 'Boston Celtics',
    scheduledStartUtc: '2026-12-15T03:00:00Z',
    status: 'SCHEDULED',
    ...overrides,
  };
}

describe('MatchEvaluator lifecycle, 2-poll settle, and deduplication', () => {
  it('skips already-finished matches on initial DB seed and avoids HTTP calls outside active windows', async () => {
    const { db, subRepo, matchRepo, evaluator } = await createHarness();
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '13',
      canonicalName: 'Los Angeles Lakers',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const fetchActiveMatches = vi.fn(async () => []);
    const provider: LeagueProvider = {
      name: 'espn-nba',
      leagueCode: 'nba',
      fetchSchedule: vi.fn(async () => [
        makeNbaMatch({
          externalMatchId: 'old-1',
          dedupKey: 'nba:old-1',
          scheduledStartUtc: '2026-12-13T03:00:00Z',
          status: 'FINAL',
          result: {
            homeScore: 110,
            awayScore: 100,
            winnerTeamId: '13',
            winnerName: 'Los Angeles Lakers',
            isDraw: false,
          },
        }),
        makeNbaMatch({
          scheduledStartUtc: '2026-12-15T20:00:00Z',
          status: 'SCHEDULED',
        }),
      ]),
      fetchActiveMatches,
      fetchPreGameRoster: vi.fn(),
    };

    await evaluator.syncSchedule(provider, 7, new Date('2026-12-15T01:00:00Z'));
    expect(matchRepo.getByDedupKey('nba:old-1')?.status).toBe('FINAL_SKIPPED');

    // Outside active window (20:00Z match checked at 01:00Z) -> zero HTTP calls
    const res = await evaluator.evaluateActiveMatches(
      'guild-1',
      provider,
      new Date('2026-12-15T01:00:00Z')
    );
    expect(res).toEqual({ preGameSent: 0, finalSent: 0 });
    expect(fetchActiveMatches).not.toHaveBeenCalled();

    db.close();
  });

  it('deduplicates head-to-head teams, handles T-15m roster fallback, and enforces 2-poll FINAL confirmation', async () => {
    const { db, subRepo, matchRepo, sent, evaluator } = await createHarness();

    // Follow BOTH teams in the same game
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
      leagueCode: 'nba',
      externalTeamId: '2',
      canonicalName: 'Boston Celtics',
      addedById: 'u2',
      addedByName: 'Alex',
    });

    let currentSnapshot = makeNbaMatch();
    const currentRoster: CanonicalRoster = {
      quality: 'expected',
      home: { teamId: '13', teamName: 'Los Angeles Lakers', players: [{ name: 'LeBron James' }] },
      away: { teamId: '2', teamName: 'Boston Celtics', players: [{ name: 'Jayson Tatum' }] },
    };

    const provider: LeagueProvider = {
      name: 'espn-nba',
      leagueCode: 'nba',
      fetchSchedule: async () => [makeNbaMatch()],
      fetchActiveMatches: async () => [currentSnapshot],
      fetchPreGameRoster: async () => currentRoster,
    };

    await evaluator.syncSchedule(provider, 7, new Date('2026-12-15T01:00:00Z'));

    // At T-40m, roster is only 'expected' -> waits for confirmed lineup
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T02:20:00Z'));
    expect(sent).toHaveLength(0);

    // At T-10m (inside 15m fallback), sends pre-game alert ONCE (even though both teams are followed)
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T02:50:00Z'));
    expect(sent).toHaveLength(1);
    expect(sent[0]?.title).toContain('Pre-Game');

    // Poll 1 of FINAL -> moves to FINAL_PENDING, does NOT send yet
    currentSnapshot = makeNbaMatch({
      status: 'FINAL',
      result: {
        homeScore: 112,
        awayScore: 108,
        winnerTeamId: '13',
        winnerName: 'Los Angeles Lakers',
        isDraw: false,
      },
    });
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T05:30:00Z'));
    expect(matchRepo.getByDedupKey('nba:401910104')?.status).toBe('FINAL_PENDING');
    expect(sent).toHaveLength(1);

    // Score changes on next poll (e.g. stat correction / overtime adjustment) -> resets to count=1
    currentSnapshot = makeNbaMatch({
      status: 'FINAL',
      result: {
        homeScore: 114,
        awayScore: 108,
        winnerTeamId: '13',
        winnerName: 'Los Angeles Lakers',
        isDraw: false,
      },
    });
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T05:33:00Z'));
    expect(matchRepo.getByDedupKey('nba:401910104')?.status).toBe('FINAL_PENDING');
    expect(sent).toHaveLength(1);

    // Second consecutive poll with same FINAL score -> sends spoiler-safe final result ONCE
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T05:36:00Z'));
    expect(matchRepo.getByDedupKey('nba:401910104')?.status).toBe('FINAL_SENT');
    expect(sent).toHaveLength(2);
    expect(sent[1]?.description).toContain('||Winner: Los Angeles Lakers — Los Angeles Lakers 114 - 108 Boston Celtics||');

    // Subsequent poll or restart never sends duplicate
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T05:40:00Z'));
    expect(sent).toHaveLength(2);

    db.close();
  });

  it('dispatches LoL expected active rosters at T-30m and BO3 spoiler-safe final results', async () => {
    const { db, subRepo, sent, evaluator } = await createHarness();
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const baseMatch: CanonicalMatch = {
      leagueCode: 'lol',
      source: 'lol-riot',
      externalMatchId: '115548128962971999',
      dedupKey: 'lol:geng_vs_t1:83236',
      tournamentName: 'LCK (BO3)',
      homeTeamId: 't1',
      awayTeamId: 'geng',
      homeName: 'T1',
      awayName: 'Gen.G Esports',
      scheduledStartUtc: '2026-12-15T08:00:00Z',
      status: 'SCHEDULED',
    };

    let current = baseMatch;
    const provider: LeagueProvider = {
      name: 'lol-riot',
      leagueCode: 'lol',
      expectedRostersOnly: true,
      fetchSchedule: async () => [baseMatch],
      fetchActiveMatches: async () => [current],
      fetchPreGameRoster: async () => ({
        quality: 'expected',
        home: { teamId: 't1', teamName: 'T1', players: [{ name: 'Faker', position: 'MID' }] },
        away: {
          teamId: 'geng',
          teamName: 'Gen.G Esports',
          players: [{ name: 'Chovy', position: 'MID' }],
        },
        note: 'Expected active squad',
      }),
    };

    await evaluator.syncSchedule(provider, 7, new Date('2026-12-15T00:00:00Z'));

    const getRoster = vi.spyOn(provider, 'fetchPreGameRoster');
    // At T-45m -> waits
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T07:15:00Z'));
    expect(getRoster).not.toHaveBeenCalled();
    expect(sent).toHaveLength(0);

    // At T-25m (inside T-30m LoL expected window) -> sends Pre-Game expected roster
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T07:35:00Z'));
    expect(sent).toHaveLength(1);
    expect(sent[0]?.description).toContain('Expected / Active Roster');

    // Two polls of FINAL -> sends BO3 spoiler-safe result
    current = {
      ...baseMatch,
      status: 'FINAL',
      result: {
        homeScore: 2,
        awayScore: 1,
        winnerTeamId: 't1',
        winnerName: 'T1',
        isDraw: false,
      },
    };
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T10:05:00Z'));
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-15T10:08:00Z'));
    expect(sent).toHaveLength(2);
    expect(sent[1]?.description).toContain('||Winner: T1 — T1 2 - 1 Gen.G Esports||');

    db.close();
  });

  it('keeps inclusive active windows and live overrides across schedule syncs', async () => {
    const { db, subRepo, matchRepo, evaluator } = await createHarness();
    const now = new Date('2026-12-15T12:00:00.123Z');
    const ago = (ms: number) => new Date(now.getTime() - ms).toISOString();
    const hour = 3600_000;
    try {
      for (const id of ['13', '2']) {
        subRepo.addSubscription({
          guildId: 'g', leagueCode: 'nba', externalTeamId: id, canonicalName: id,
          addedById: 'u', addedByName: 'Justin',
        });
      }
      const matches = [6 * hour, 6 * hour + 1, 8 * hour, 9 * hour, -75 * 60_000, -75 * 60_000 - 1]
        .map((age, i) => makeNbaMatch({ dedupKey: String(i), scheduledStartUtc: ago(age) }));
      matchRepo.syncSchedule(matches, () => 'SCHEDULED');
      for (const { dedupKey } of matches) {
        matchRepo.updateMatchState(dedupKey, 'SCHEDULED', 0, '{}', ago(2 * hour + 1));
      }
      matchRepo.updateMatchState('2', 'POSTPONED', 0, '{}', ago(2 * hour));
      matchRepo.updateMatchState('3', 'FINAL_PENDING', 1, '{"period":4}', ago(7 * hour));
      expect(matchRepo.listActiveWindowMatches('g', 'nba', now).map((m) => m.dedupKey))
        .toEqual(['3', '2', '0', '4']);
      expect(evaluator.hasFastPollMatch('other', now)).toBe(false);
      expect(evaluator.hasFastPollMatch('g', now)).toBe(true);
      matchRepo.updateMatchState('0', 'FINAL_SENT', 2, '{}', ago(0));
      const finished = matchRepo.getByDedupKey('0');
      matchRepo.syncSchedule(matches.map((m) => ({ ...m, homeName: 'Updated' })), () => 'SCHEDULED');
      expect(matchRepo.getByDedupKey('0')).toEqual(finished);
      expect(matchRepo.getByDedupKey('3')).toMatchObject({
        homeName: 'Updated', status: 'FINAL_PENDING', finalConfirmCount: 1, lastPayloadJson: '{"period":4}',
      });
    } finally {
      db.close();
    }
  });
});
