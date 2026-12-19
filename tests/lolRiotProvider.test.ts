import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { DEFAULT_LOL_ESPORTS_API_KEY, loadEnv } from '../src/config/env.js';
import type { TrackedMatchRecord } from '../src/domain/types.js';
import { createLolRiotProvider } from '../src/providers/lol/riotProvider.js';
import {
  buildLolDedupKey,
  getRiotTeamSlug,
  resolveLolTeamId,
} from '../src/providers/lol/teamMapper.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function readJsonFixture(name: string): unknown {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES_DIR, name), 'utf8')) as unknown;
}

describe('LoL teamMapper and env LOL_ESPORTS_API_KEY default', () => {
  it('maps 2026 LCK team codes and rebranded names to stable canonical IDs', () => {
    expect(resolveLolTeamId('T1', 'T1')).toBe('t1');
    expect(resolveLolTeamId('GEN', 'Gen.G Esports')).toBe('geng');
    expect(resolveLolTeamId('KRX', 'KIWOOM DRX')).toBe('drx');
    expect(resolveLolTeamId('DNS', 'DN SOOPers')).toBe('dnf');
    expect(resolveLolTeamId('BRO', 'HANJIN BRION')).toBe('bro');
    expect(resolveLolTeamId('G2', 'G2 Esports')).toBe('g2');

    expect(getRiotTeamSlug('geng')).toBe('gen-g');
    expect(getRiotTeamSlug('dnf')).toBe('dn-soopers');

    // Symmetric dedup key regardless of home/away ordering
    expect(buildLolDedupKey('t1', 'geng', '2026-12-15T08:00:00Z')).toBe(
      buildLolDedupKey('geng', 't1', '2026-12-15T08:00:00Z')
    );
  });

  it('defaults LOL_ESPORTS_API_KEY when omitted and allows overriding via env', () => {
    const defaultConfig = loadEnv({
      DISCORD_BOT_TOKEN: 't',
      DISCORD_CLIENT_ID: 'c',
      DISCORD_GUILD_ID: 'g',
    });
    expect(defaultConfig.lolEsportsApiKey).toBe(DEFAULT_LOL_ESPORTS_API_KEY);

    const customConfig = loadEnv({
      DISCORD_BOT_TOKEN: 't',
      DISCORD_CLIENT_ID: 'c',
      DISCORD_GUILD_ID: 'g',
      LOL_ESPORTS_API_KEY: 'custom-key',
    });
    expect(customConfig.lolEsportsApiKey).toBe('custom-key');
  });
});

describe('Riot LoL Esports provider', () => {
  it('discovers official leagues once, filters TBD matches, and parses BO3 outcomes', async () => {
    const leagues = readJsonFixture('lol-riot-leagues.json');
    const schedule = readJsonFixture('lol-riot-schedule.json');

    const fetcher = vi.fn(async (url: string) => {
      if (url.includes('getLeagues')) {
        return leagues;
      }
      if (url.includes('leagueId=98767991310872058')) {
        return schedule;
      }
      return { data: { schedule: { events: [] } } };
    });

    const provider = createLolRiotProvider({
      apiKey: 'test-key',
      fetcher,
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });

    const matches = await provider.fetchSchedule(7);

    // 1 getLeagues call + 4 official league schedule calls (excludes lck_challengers_league)
    expect(fetcher).toHaveBeenCalledTimes(5);
    expect(fetcher).toHaveBeenCalledWith(
      expect.stringContaining('getLeagues'),
      expect.objectContaining({ headers: { 'x-api-key': 'test-key' } })
    );

    // TBD event excluded -> 3 real matches
    expect(matches).toHaveLength(3);

    const upcoming = matches.find((m) => m.externalMatchId === '115548128962971999');
    expect(upcoming?.tournamentName).toBe('LCK — Week 1 (BO3)');
    expect(upcoming?.homeTeamId).toBe('t1');
    expect(upcoming?.awayTeamId).toBe('geng');
    expect(upcoming?.status).toBe('SCHEDULED');

    const tracked = {
      ...upcoming!, id: 1, status: 'SCHEDULED' as const, finalConfirmCount: 0,
      lastPayloadJson: '{}', updatedAt: upcoming!.scheduledStartUtc,
    };
    fetcher.mockClear();
    expect(await provider.fetchActiveMatches([tracked])).toEqual([upcoming]);
    expect(fetcher).toHaveBeenCalledTimes(1);
    fetcher.mockClear();
    fetcher.mockResolvedValueOnce({ data: { schedule: { events: [] } } });
    expect(await provider.fetchActiveMatches([tracked])).toEqual([]);
    expect(fetcher).toHaveBeenCalledTimes(4);

    const rebranded = matches.find((m) => m.externalMatchId === '115548128963037519');
    expect(rebranded?.homeTeamId).toBe('bro');
    expect(rebranded?.awayTeamId).toBe('drx');
    expect(rebranded?.result).toEqual({
      homeScore: 1,
      awayScore: 2,
      winnerTeamId: 'drx',
      winnerName: 'KIWOOM DRX',
      isDraw: false,
    });
  });

  it('extracts expected 5-role active squad from Riot getTeams and handles missing opponent gracefully', async () => {
    const teamsMap = readJsonFixture('lol-riot-teams.json') as Record<string, unknown>;
    const provider = createLolRiotProvider({
      fetcher: vi.fn(async (url: string) => {
        if (url.includes('id=t1')) return teamsMap['t1'];
        if (url.includes('id=gen-g')) return teamsMap['gen-g'];
        throw new Error('404 Not Found');
      }),
    });

    const match: TrackedMatchRecord = {
      id: 1,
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
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-15T00:00:00Z',
    };

    const roster = await provider.fetchPreGameRoster(match);
    expect(roster.quality).toBe('expected');
    expect(roster.home.players).toHaveLength(5);
    expect(roster.home.players.map((p) => p.name)).toEqual([
      'Doran',
      'Oner',
      'Faker',
      'Gumayusi',
      'Keria',
    ]);
    expect(roster.away.players).toHaveLength(5);

    // Missing international opponent slug does not fail the roster fetch
    const partial = await provider.fetchPreGameRoster({
      ...match,
      awayTeamId: 'g2',
      awayName: 'G2 Esports',
    });
    expect(partial.quality).toBe('expected');
    expect(partial.home.players).toHaveLength(5);
    expect(partial.away.players).toHaveLength(0);
  });

  it('rejects malformed Riot API payloads via Zod', async () => {
    const provider = createLolRiotProvider({
      fetcher: vi.fn(async () => ({ bad: true })),
    });
    await expect(provider.fetchSchedule(7)).rejects.toThrow();
  });
});
