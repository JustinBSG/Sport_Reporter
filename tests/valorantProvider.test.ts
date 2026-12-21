import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import type { CanonicalMatch, LeagueProvider, TrackedMatchRecord } from '../src/domain/types.js';
import { createValorantRiotProvider, mapValorantRiotEventToMatch } from '../src/providers/valorant/riotProvider.js';
import { createValorantHybridProvider } from '../src/providers/valorant/valorantHybridProvider.js';
import { parseVlrMatchListHtml, parseVlrTeamRosterHtml } from '../src/providers/valorant/vlrProvider.js';

function makeMatch(overrides: Partial<CanonicalMatch> = {}): CanonicalMatch {
  return {
    leagueCode: 'valorant',
    source: 'valorant-riot',
    externalMatchId: 'm-1',
    dedupKey: 'valorant:lev_vs_prx:83000',
    tournamentName: 'Masters London — Playoffs (BO5)',
    homeTeamId: 'prx',
    awayTeamId: 'lev',
    homeName: 'Paper Rex',
    awayName: 'Leviatán Esports',
    scheduledStartUtc: '2026-06-20T13:00:00Z',
    status: 'SCHEDULED',
    ...overrides,
  };
}

describe('Valorant Riot, VLR, and hybrid providers', () => {
  it('maps Riot schedule events and filters TBD placeholders', () => {
    const tbd = mapValorantRiotEventToMatch({
      startTime: '2027-01-15T10:00:00Z',
      state: 'unstarted',
      type: 'match',
      match: {
        id: 'tbd-1',
        teams: [
          { name: 'TBD', code: 'TBD' },
          { name: 'Paper Rex', code: 'PRX' },
        ],
      },
    });
    expect(tbd).toBeNull();

    const mapped = mapValorantRiotEventToMatch({
      startTime: '2026-06-20T13:00:00Z',
      state: 'completed',
      type: 'match',
      blockName: 'Playoffs',
      league: { name: 'Masters', slug: 'vct_masters' },
      tournament: { split: { name: 'Masters London' } },
      match: {
        id: '115576357311356593',
        strategy: { count: 5 },
        teams: [
          { name: 'Paper Rex', code: 'PRX', result: { outcome: 'loss', gameWins: 2 } },
          { name: 'Leviatán Esports', code: 'LEV', result: { outcome: 'win', gameWins: 3 } },
        ],
      },
    });
    expect(mapped?.status).toBe('FINAL');
    expect(mapped?.tournamentName).toBe('Masters London — Playoffs (BO5)');
    expect(mapped?.result?.winnerTeamId).toBe('lev');
    expect(mapped?.result?.homeScore).toBe(2);
    expect(mapped?.result?.awayScore).toBe(3);
  });

  it('parses VLR /matches list and /team active roster HTML', () => {
    const listHtml = `
      <a href="/803557/100-thieves-vs-fnatic-sen-city-classic-2026-gf" class="wf-module-item match-item mod-color">
        <div class="match-item-vs">
          <div class="match-item-vs-team-name">100 Thieves</div>
          <div class="match-item-vs-team-score">2</div>
          <div class="match-item-vs-team-name">FNATIC</div>
          <div class="match-item-vs-team-score">0</div>
        </div>
        <div class="ml-status">Completed</div>
        <div class="ml-eta"></div>
        <div class="match-item-event-series">SEN City Classic 2026</div>
      </a>
    `;
    const list = parseVlrMatchListHtml(listHtml, {
      isResultsPage: true,
      now: new Date('2026-12-21T00:00:00Z'),
    });
    expect(list).toHaveLength(1);
    expect(list[0]?.externalMatchId).toBe('vlr:803557');
    expect(list[0]?.status).toBe('FINAL');
    expect(list[0]?.result?.winnerTeamId).toBe('100t');

    const rosterHtml = `
      <div class="team-roster-item"><div class="team-roster-item-name-alias">vora</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">Cryocells</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">Asuna</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">bang</div></div>
      <div class="team-roster-item"><div class="team-roster-item-name-alias">Timotino</div></div>
      <div class="team-roster-item mod-coach"><div class="team-roster-item-name-alias">Zikz</div></div>
    `;
    const players = parseVlrTeamRosterHtml(rosterHtml);
    expect(players.map((p) => p.name)).toEqual(['vora', 'Cryocells', 'Asuna', 'bang', 'Timotino']);
  });

  it('merges Riot + VLR with Riot priority, fails over after 3 Riot failures, and pulls VLR rosters', async () => {
    let failRiot = false;
    const riotMatch = makeMatch({ source: 'valorant-riot', externalMatchId: 'riot-1' });
    const vlrOverlap = makeMatch({ source: 'valorant-vlr', externalMatchId: 'vlr:999' });
    const vlrOnly = makeMatch({
      source: 'valorant-vlr',
      externalMatchId: 'vlr:803557',
      dedupKey: 'valorant:100t_vs_fnc:83001',
      homeTeamId: '100t',
      awayTeamId: 'fnc',
      homeName: '100 Thieves',
      awayName: 'FNATIC',
    });

    const riotProvider: LeagueProvider = {
      name: 'valorant-riot',
      leagueCode: 'valorant',
      expectedRostersOnly: true,
      fetchSchedule: vi.fn(async () => {
        if (failRiot) throw new Error('Riot 503');
        return [riotMatch];
      }),
      fetchActiveMatches: vi.fn(async () => [riotMatch]),
      fetchPreGameRoster: vi.fn(async (m) => ({
        quality: 'unavailable',
        home: { teamId: m.homeTeamId, teamName: m.homeName, players: [] },
        away: { teamId: m.awayTeamId, teamName: m.awayName, players: [] },
      })),
    };

    const vlrProvider: LeagueProvider = {
      name: 'valorant-vlr',
      leagueCode: 'valorant',
      expectedRostersOnly: true,
      fetchSchedule: vi.fn(async () => [vlrOverlap, vlrOnly]),
      fetchActiveMatches: vi.fn(async () => [vlrOverlap]),
      fetchPreGameRoster: vi.fn(async (m) => ({
        quality: 'expected',
        home: { teamId: m.homeTeamId, teamName: m.homeName, players: [{ name: 'vora' }] },
        away: { teamId: m.awayTeamId, teamName: m.awayName, players: [{ name: 'kaajak' }] },
      })),
    };

    const hybrid = createValorantHybridProvider({
      riotProvider,
      vlrProvider,
      logger: createLogger('silent'),
      failoverThreshold: 3,
      vlrActivePollCooldownMs: 0,
    });

    const merged = await hybrid.fetchSchedule(7);
    expect(merged).toHaveLength(2);
    expect(merged.find((m) => m.dedupKey === riotMatch.dedupKey)?.source).toBe('valorant-riot');
    expect(merged.find((m) => m.dedupKey === vlrOnly.dedupKey)?.source).toBe('valorant-vlr');

    const tracked = { ...vlrOnly, id: 1, finalConfirmCount: 0, lastPayloadJson: '{}', updatedAt: '' } as TrackedMatchRecord;
    const roster = await hybrid.fetchPreGameRoster(tracked);
    expect(roster.quality).toBe('expected');
    expect(roster.home.players[0]?.name).toBe('vora');

    failRiot = true;
    await hybrid.fetchSchedule(7);
    await hybrid.fetchSchedule(7);
    expect(hybrid.isRiotDegraded()).toBe(false);
    await hybrid.fetchSchedule(7);
    expect(hybrid.isRiotDegraded()).toBe(true);
    expect(hybrid.getConsecutiveRiotFailures()).toBe(3);

    // Riot provider smoke check with empty leagues
    const emptyRiot = createValorantRiotProvider({
      apiKey: 'test',
      fetcher: async () => ({ data: { leagues: [] } }),
    });
    expect(await emptyRiot.fetchSchedule(7)).toEqual([]);
  });
});
