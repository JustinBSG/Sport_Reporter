import { describe, expect, it, vi } from 'vitest';
import type {
  CanonicalMatch,
  CanonicalRoster,
  LeagueProvider,
  TrackedMatchRecord,
} from '../src/domain/types.js';
import { createLolHybridProvider, mergeLolMatches } from '../src/providers/lol/lolHybridProvider.js';
import { buildLolDedupKey } from '../src/providers/lol/teamMapper.js';

function makeMatch(overrides: Partial<CanonicalMatch> = {}): CanonicalMatch {
  const homeTeamId = overrides.homeTeamId ?? 't1';
  const awayTeamId = overrides.awayTeamId ?? 'geng';
  const scheduledStartUtc = overrides.scheduledStartUtc ?? '2026-12-15T08:00:00.000Z';
  return {
    leagueCode: 'lol',
    source: overrides.source ?? 'lol-riot',
    externalMatchId: overrides.externalMatchId ?? 'ext-1',
    dedupKey: overrides.dedupKey ?? buildLolDedupKey(homeTeamId, awayTeamId, scheduledStartUtc),
    tournamentName: overrides.tournamentName ?? 'LCK — Week 1 (BO3)',
    homeTeamId,
    awayTeamId,
    homeName: overrides.homeName ?? 'T1',
    awayName: overrides.awayName ?? 'Gen.G Esports',
    scheduledStartUtc,
    status: overrides.status ?? 'SCHEDULED',
    result: overrides.result,
  };
}

function makeTracked(overrides: Partial<TrackedMatchRecord> = {}): TrackedMatchRecord {
  return {
    id: 1,
    leagueCode: 'lol',
    source: overrides.source ?? 'lol-riot',
    externalMatchId: overrides.externalMatchId ?? 'ext-1',
    dedupKey: overrides.dedupKey ?? buildLolDedupKey('t1', 'geng', '2026-12-15T08:00:00.000Z'),
    tournamentName: overrides.tournamentName ?? 'LCK — Week 1 (BO3)',
    homeTeamId: overrides.homeTeamId ?? 't1',
    awayTeamId: overrides.awayTeamId ?? 'geng',
    homeName: overrides.homeName ?? 'T1',
    awayName: overrides.awayName ?? 'Gen.G Esports',
    scheduledStartUtc: overrides.scheduledStartUtc ?? '2026-12-15T08:00:00.000Z',
    status: 'SCHEDULED',
    finalConfirmCount: 0,
    lastPayloadJson: '{}',
    updatedAt: '2026-12-15T00:00:00.000Z',
  };
}

describe('LoL hybrid provider', () => {
  it('merges official Riot and third-party Leaguepedia schedules with Riot priority on dedupKey overlap', async () => {
    const sharedDedup = buildLolDedupKey('t1', 'geng', '2026-12-15T08:00:00Z');
    const riotLck = makeMatch({
      source: 'lol-riot',
      externalMatchId: 'riot-123',
      dedupKey: sharedDedup,
      tournamentName: 'LCK — Week 1 (BO3)',
    });
    const lpLckDuplicate = makeMatch({
      source: 'lol-leaguepedia',
      externalMatchId: 'lp-lck-123',
      dedupKey: sharedDedup,
      tournamentName: 'LCK 2026 — Week 1 (BO3)',
    });
    const lpEwc = makeMatch({
      source: 'lol-leaguepedia',
      externalMatchId: 'lp-ewc-1',
      homeTeamId: 't1',
      awayTeamId: 'g2',
      homeName: 'T1',
      awayName: 'G2 Esports',
      scheduledStartUtc: '2026-12-16T14:00:00.000Z',
      tournamentName: 'Esports World Cup 2026 — Semifinals (BO3)',
    });

    expect(mergeLolMatches([lpLckDuplicate, lpEwc], [riotLck])).toHaveLength(2);

    const riotProvider: LeagueProvider = {
      name: 'lol-riot',
      leagueCode: 'lol',
      fetchSchedule: vi.fn(async () => [riotLck]),
      fetchActiveMatches: vi.fn(async () => [riotLck]),
      fetchPreGameRoster: vi.fn(),
    };
    const leaguepediaProvider: LeagueProvider = {
      name: 'lol-leaguepedia',
      leagueCode: 'lol',
      fetchSchedule: vi.fn(async () => [lpLckDuplicate, lpEwc]),
      fetchActiveMatches: vi.fn(async () => [lpEwc]),
      fetchPreGameRoster: vi.fn(),
    };

    const hybrid = createLolHybridProvider({ riotProvider, leaguepediaProvider });
    const merged = await hybrid.fetchSchedule(7);

    expect(merged).toHaveLength(2);
    expect(merged[0]?.source).toBe('lol-riot');
    expect(merged[0]?.externalMatchId).toBe('riot-123');
    expect(merged[1]?.source).toBe('lol-leaguepedia');
    expect(merged[1]?.tournamentName).toContain('Esports World Cup 2026');
  });

  it('tracks consecutive Riot failures, warns at failover threshold, recovers on success, and throws only when both fail', async () => {
    const lpMatch = makeMatch({
      source: 'lol-leaguepedia',
      externalMatchId: 'lp-1',
      tournamentName: 'LCK 2026 — Week 1 (BO3)',
    });
    const riotMatch = makeMatch({ source: 'lol-riot', externalMatchId: 'riot-1' });

    let riotShouldFail = true;
    let lpShouldFail = false;

    const riotProvider: LeagueProvider = {
      name: 'lol-riot',
      leagueCode: 'lol',
      fetchSchedule: vi.fn(async () => {
        if (riotShouldFail) {
          throw new Error('Riot 503');
        }
        return [riotMatch];
      }),
      fetchActiveMatches: vi.fn(async () => []),
      fetchPreGameRoster: vi.fn(),
    };

    const leaguepediaProvider: LeagueProvider = {
      name: 'lol-leaguepedia',
      leagueCode: 'lol',
      fetchSchedule: vi.fn(async () => {
        if (lpShouldFail) {
          throw new Error('Leaguepedia 429');
        }
        return [lpMatch];
      }),
      fetchActiveMatches: vi.fn(async () => []),
      fetchPreGameRoster: vi.fn(),
    };

    const warn = vi.fn();
    const info = vi.fn();
    const logger = { warn, info } as unknown as Parameters<
      typeof createLolHybridProvider
    >[0]['logger'];

    const hybrid = createLolHybridProvider({
      riotProvider,
      leaguepediaProvider,
      logger,
      failoverThreshold: 3,
    });

    // Failures 1 & 2: not degraded yet, still returns Leaguepedia match
    await expect(hybrid.fetchSchedule(3)).resolves.toEqual([lpMatch]);
    expect(hybrid.getConsecutiveRiotFailures()).toBe(1);
    expect(hybrid.isRiotDegraded()).toBe(false);

    await expect(hybrid.fetchSchedule(3)).resolves.toEqual([lpMatch]);
    expect(hybrid.getConsecutiveRiotFailures()).toBe(2);
    expect(hybrid.isRiotDegraded()).toBe(false);

    // Failure 3: reaches threshold -> degraded + failover warning
    await expect(hybrid.fetchSchedule(3)).resolves.toEqual([lpMatch]);
    expect(hybrid.getConsecutiveRiotFailures()).toBe(3);
    expect(hybrid.isRiotDegraded()).toBe(true);
    expect(warn).toHaveBeenCalledWith(
      expect.objectContaining({ consecutiveFailures: 3 }),
      expect.stringContaining('failing over')
    );

    // Recovery resets failure count and logs recovery
    riotShouldFail = false;
    const recovered = await hybrid.fetchSchedule(3);
    expect(recovered[0]?.source).toBe('lol-riot');
    expect(hybrid.getConsecutiveRiotFailures()).toBe(0);
    expect(hybrid.isRiotDegraded()).toBe(false);
    expect(info).toHaveBeenCalledWith(
      expect.objectContaining({ previousFailures: 3 }),
      expect.stringContaining('recovered')
    );

    // Both failing throws aggregated error
    riotShouldFail = true;
    lpShouldFail = true;
    await expect(hybrid.fetchSchedule(3)).rejects.toThrow('Both LoL sources failed');
  });

  it('performs bidirectional pre-game roster failover between Riot and Leaguepedia', async () => {
    const sampleRoster = (note: string): CanonicalRoster => ({
      quality: 'expected',
      home: {
        teamId: 't1',
        teamName: 'T1',
        players: [{ name: 'Faker', position: 'MID' }],
      },
      away: {
        teamId: 'g2',
        teamName: 'G2 Esports',
        players: [{ name: 'Caps', position: 'MID' }],
      },
      note,
    });

    const unavailableRoster: CanonicalRoster = {
      quality: 'unavailable',
      home: { teamId: 't1', teamName: 'T1', players: [] },
      away: { teamId: 'g2', teamName: 'G2 Esports', players: [] },
    };

    const riotFetchRoster = vi.fn(async () => unavailableRoster);
    const lpFetchRoster = vi.fn(async () => sampleRoster('from-leaguepedia'));

    const hybrid = createLolHybridProvider({
      riotProvider: {
        name: 'lol-riot',
        leagueCode: 'lol',
        fetchSchedule: vi.fn(async () => []),
        fetchActiveMatches: vi.fn(async () => []),
        fetchPreGameRoster: riotFetchRoster,
      },
      leaguepediaProvider: {
        name: 'lol-leaguepedia',
        leagueCode: 'lol',
        fetchSchedule: vi.fn(async () => []),
        fetchActiveMatches: vi.fn(async () => []),
        fetchPreGameRoster: lpFetchRoster,
      },
    });

    // Official match falls back to Leaguepedia when Riot returns unavailable
    const lckTracked = makeTracked({ source: 'lol-riot' });
    const lckRoster = await hybrid.fetchPreGameRoster(lckTracked);
    expect(riotFetchRoster).toHaveBeenCalledTimes(1);
    expect(lpFetchRoster).toHaveBeenCalledTimes(1);
    expect(lckRoster.note).toBe('from-leaguepedia');

    // Third-party match prefers Leaguepedia directly without calling Riot first
    lpFetchRoster.mockClear();
    riotFetchRoster.mockClear();
    const ewcTracked = makeTracked({
      source: 'lol-leaguepedia',
      awayTeamId: 'g2',
      awayName: 'G2 Esports',
      tournamentName: 'Esports World Cup 2026 — Semifinals (BO3)',
    });
    const ewcRoster = await hybrid.fetchPreGameRoster(ewcTracked);
    expect(lpFetchRoster).toHaveBeenCalledTimes(1);
    expect(riotFetchRoster).not.toHaveBeenCalled();
    expect(ewcRoster.note).toBe('from-leaguepedia');

    // Third-party match falls back to Riot if Leaguepedia throws/returns unavailable
    lpFetchRoster.mockRejectedValueOnce(new Error('Leaguepedia down'));
    riotFetchRoster.mockResolvedValueOnce(sampleRoster('from-riot-fallback'));
    const fallbackRoster = await hybrid.fetchPreGameRoster(ewcTracked);
    expect(fallbackRoster.note).toBe('from-riot-fallback');
  });
});
