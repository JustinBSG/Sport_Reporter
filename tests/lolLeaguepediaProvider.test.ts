import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import type { TrackedMatchRecord } from '../src/domain/types.js';
import { createLolLeaguepediaProvider } from '../src/providers/lol/leaguepediaProvider.js';
import {
  buildLolDedupKey,
  getLeaguepediaTeamNames,
  LCK_LEAGUEPEDIA_TEAM_NAMES,
  resolveLolTeamId,
} from '../src/providers/lol/teamMapper.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function readJsonFixture(name: string): unknown {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES_DIR, name), 'utf8')) as unknown;
}

describe('Leaguepedia teamMapper helpers', () => {
  it('maps LCK and international wiki names consistently', () => {
    expect(LCK_LEAGUEPEDIA_TEAM_NAMES).toContain('T1');
    expect(LCK_LEAGUEPEDIA_TEAM_NAMES).toContain('Gen.G');
    expect(LCK_LEAGUEPEDIA_TEAM_NAMES).toContain('DN SOOPers');
    expect(getLeaguepediaTeamNames('g2')).toEqual(['G2 Esports']);
    expect(getLeaguepediaTeamNames('blg')).toEqual(['Bilibili Gaming']);
    expect(resolveLolTeamId('', 'G2 Esports')).toBe('g2');
    expect(resolveLolTeamId('', 'Bilibili Gaming')).toBe('blg');
  });
});

describe('Leaguepedia Cargo provider', () => {
  it('parses third-party tournaments, scores, and preserves Riot-compatible dedupKey', async () => {
    const matchFixture = readJsonFixture('lol-leaguepedia-matches.json');
    const fetcher = vi.fn(async () => matchFixture);

    const provider = createLolLeaguepediaProvider({
      fetcher,
      minIntervalMs: 0,
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });

    const matches = await provider.fetchSchedule(7);
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(fetcher).toHaveBeenCalledWith(
      expect.stringContaining('tables=MatchSchedule%3DMS'),
      expect.any(Object)
    );

    // 6 fixture rows minus 1 TBD row = 5 valid matches
    expect(matches).toHaveLength(5);

    const ewcCompleted = matches.find(
      (m) => m.tournamentName === 'Esports World Cup 2026 — Semifinals (BO3)' && m.status === 'FINAL'
    );
    expect(ewcCompleted).toBeDefined();
    expect(ewcCompleted?.source).toBe('lol-leaguepedia');
    expect(ewcCompleted?.homeTeamId).toBe('t1');
    expect(ewcCompleted?.awayTeamId).toBe('g2');
    expect(ewcCompleted?.result).toEqual({
      homeScore: 2,
      awayScore: 1,
      winnerTeamId: 't1',
      winnerName: 'T1',
      isDraw: false,
    });

    const kespa = matches.find((m) => m.tournamentName.includes('KeSPA Cup 2026'));
    expect(kespa?.status).toBe('FINAL');
    expect(kespa?.result?.winnerTeamId).toBe('hle');
    expect(kespa?.result?.homeScore).toBe(0);
    expect(kespa?.result?.awayScore).toBe(2);

    const redBull = matches.find((m) => m.tournamentName.includes('Red Bull'));
    expect(redBull?.tournamentName).toBe('Red Bull League of Its Own 2026 — Showmatch');
    expect(redBull?.status).toBe('FINAL');

    // Overlapping official LCK match shares exact dedupKey format with Riot
    const lckOverlap = matches.find((m) => m.tournamentName.startsWith('LCK 2026'));
    expect(lckOverlap?.dedupKey).toBe(
      buildLolDedupKey('t1', 'geng', '2026-12-15T08:00:00Z')
    );
  });

  it('extracts pre-game TournamentRosters, stripping wiki disambiguators and coaches', async () => {
    const matchFixture = readJsonFixture('lol-leaguepedia-matches.json');
    const rosterFixture = readJsonFixture('lol-leaguepedia-rosters.json');

    const fetcher = vi.fn(async (url: string) => {
      if (url.includes('TournamentRosters')) {
        return rosterFixture;
      }
      return matchFixture;
    });

    const provider = createLolLeaguepediaProvider({
      fetcher,
      minIntervalMs: 0,
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });

    const matches = await provider.fetchSchedule(7);
    const ewcScheduled = matches.find(
      (m) =>
        m.tournamentName === 'Esports World Cup 2026 — Semifinals (BO3)' &&
        m.status === 'SCHEDULED'
    )!;

    const tracked: TrackedMatchRecord = {
      id: 1,
      leagueCode: 'lol',
      source: ewcScheduled.source,
      externalMatchId: ewcScheduled.externalMatchId,
      dedupKey: ewcScheduled.dedupKey,
      tournamentName: ewcScheduled.tournamentName,
      homeTeamId: ewcScheduled.homeTeamId,
      awayTeamId: ewcScheduled.awayTeamId,
      homeName: ewcScheduled.homeName,
      awayName: ewcScheduled.awayName,
      scheduledStartUtc: ewcScheduled.scheduledStartUtc,
      status: 'SCHEDULED',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-15T00:00:00Z',
    };

    const roster = await provider.fetchPreGameRoster(tracked);
    expect(roster.quality).toBe('expected');
    expect(roster.home.players).toEqual([
      { name: 'Doran', position: 'TOP' },
      { name: 'Oner', position: 'JUNGLE' },
      { name: 'Faker', position: 'MID' },
      { name: 'Peyz', position: 'BOTTOM' },
      { name: 'Keria', position: 'SUPPORT' },
    ]);
    expect(roster.away.players).toEqual([
      { name: 'BrokenBlade', position: 'TOP' },
      { name: 'SkewMond', position: 'JUNGLE' },
      { name: 'Caps', position: 'MID' },
      { name: 'Hans Sama', position: 'BOTTOM' },
      { name: 'Labrov', position: 'SUPPORT' },
    ]);
  });

  it('enforces strict serial pacing between consecutive Cargo calls', async () => {
    const emptyCargo = { cargoquery: [] };
    const callTimestamps: number[] = [];

    const fetcher = vi.fn(async () => {
      callTimestamps.push(Date.now());
      return emptyCargo;
    });

    const provider = createLolLeaguepediaProvider({
      fetcher,
      minIntervalMs: 40,
      nowProvider: () => new Date(),
    });

    await Promise.all([provider.fetchSchedule(3), provider.fetchSchedule(3)]);
    expect(callTimestamps).toHaveLength(2);
    expect(callTimestamps[1]! - callTimestamps[0]!).toBeGreaterThanOrEqual(30);
  });

  it('authenticates via MediaWiki bot cookie handshake and falls back gracefully if login fails', async () => {
    const emptyCargo = { cargoquery: [] };
    const fetcher = vi.fn(async () => emptyCargo);

    const fetchImpl = vi.fn(async (input: string | URL | Request, init?: RequestInit) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('meta=tokens')) {
        return new Response(
          JSON.stringify({ query: { tokens: { logintoken: 'tok+123\\' } } }),
          {
            status: 200,
            headers: {
              'content-type': 'application/json',
              'set-cookie': 'fandom_session=abc123; Path=/; HttpOnly',
            },
          }
        );
      }

      const headers = new Headers(init?.headers);
      expect(headers.get('cookie')).toContain('fandom_session=abc123');
      return new Response(JSON.stringify({ login: { result: 'Success' } }), {
        status: 200,
        headers: {
          'content-type': 'application/json',
          'set-cookie': 'fandom_auth=logged_in_cookie; Path=/; HttpOnly',
        },
      });
    });

    const provider = createLolLeaguepediaProvider({
      botUser: 'TestBot@Worker',
      botPass: 'secret-pass',
      minIntervalMs: 0,
      fetcher,
      fetchImpl: fetchImpl as unknown as typeof fetch,
    });

    await provider.fetchSchedule(3);

    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(fetcher).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        headers: expect.objectContaining({
          Cookie: expect.stringContaining('fandom_auth=logged_in_cookie'),
        }),
      })
    );

    // Fallback test when login fails
    const failingFetchImpl = vi.fn(async () => new Response('Forbidden', { status: 403 }));
    const fallbackFetcher = vi.fn(async () => emptyCargo);
    const fallbackProvider = createLolLeaguepediaProvider({
      botUser: 'BrokenBot@Worker',
      botPass: 'wrong',
      minIntervalMs: 0,
      fetcher: fallbackFetcher,
      fetchImpl: failingFetchImpl as unknown as typeof fetch,
    });

    await expect(fallbackProvider.fetchSchedule(3)).resolves.toEqual([]);
    expect(fallbackFetcher).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        headers: expect.not.objectContaining({ Cookie: expect.any(String) }),
      })
    );
  });

  it('prefers main-event Worlds and EWC TournamentRosters over qualifiers when overviewPage is not cached', async () => {
    const multiEventRosters = {
      cargoquery: [
        {
          title: {
            Team: 'T1',
            OverviewPage: 'Esports World Cup 2026/Online Qualifiers/Korea',
            RosterLinks: 'WrongQualPlayer;;Oner;;Faker;;Peyz;;Keria',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support',
          },
        },
        {
          title: {
            Team: 'T1',
            OverviewPage: 'Esports World Cup 2026',
            RosterLinks: 'Doran (Choi Hyeon-jun);;Oner;;Faker;;Peyz;;Keria',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support',
          },
        },
        {
          title: {
            Team: 'T1',
            OverviewPage: '2025 Season World Championship/Main Event',
            RosterLinks: 'Zeus;;Oner;;Faker;;Gumayusi;;Keria',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support',
          },
        },
        {
          title: {
            Team: 'T1',
            OverviewPage: '2026 Season World Championship/Main Event',
            RosterLinks: 'Doran (Choi Hyeon-jun);;Oner;;Faker;;Peyz;;Keria',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support',
          },
        },
        {
          title: {
            Team: 'Bilibili Gaming',
            OverviewPage: '2026 Season World Championship/Main Event',
            RosterLinks: 'Bin (Chen Ze-Bin);;Xun;;Knight (Zhuo Ding);;Viper (Park Do-hyeon);;ON',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support',
          },
        },
      ],
    };

    const fetcher = vi.fn(async () => multiEventRosters);
    const provider = createLolLeaguepediaProvider({
      fetcher,
      minIntervalMs: 0,
    });

    const worldsTracked: TrackedMatchRecord = {
      id: 1,
      leagueCode: 'lol',
      source: 'lol-riot',
      externalMatchId: '115660540726095121',
      dedupKey: 'lol:blg_vs_t1:83000',
      tournamentName: 'Worlds — Semifinals (BO5)',
      homeTeamId: 'blg',
      awayTeamId: 't1',
      homeName: 'BILIBILI GAMING',
      awayName: 'T1',
      scheduledStartUtc: '2026-11-08T22:00:00Z',
      status: 'FINAL',
      finalConfirmCount: 2,
      lastPayloadJson: '{}',
      updatedAt: '2026-11-08T22:00:00Z',
    };

    const worldsRoster = await provider.fetchPreGameRoster(worldsTracked);
    expect(fetcher).toHaveBeenCalledWith(
      expect.stringContaining('2026'),
      expect.any(Object)
    );
    expect(worldsRoster.home.players.map((p) => p.name)).toEqual([
      'Bin',
      'Xun',
      'Knight',
      'Viper',
      'ON',
    ]);
    expect(worldsRoster.away.players.map((p) => p.name)).toEqual([
      'Doran',
      'Oner',
      'Faker',
      'Peyz',
      'Keria',
    ]);

    const ewcTracked: TrackedMatchRecord = {
      ...worldsTracked,
      source: 'lol-leaguepedia',
      tournamentName: 'Esports World Cup 2026 — Semifinals (BO3)',
      homeTeamId: 't1',
      awayTeamId: 'geng',
      homeName: 'T1',
      awayName: 'Gen.G',
      scheduledStartUtc: '2026-07-18T11:00:00Z',
    };

    const ewcRoster = await provider.fetchPreGameRoster(ewcTracked);
    expect(ewcRoster.home.players.map((p) => p.name)).toEqual([
      'Doran',
      'Oner',
      'Faker',
      'Peyz',
      'Keria',
    ]);
  });
});
