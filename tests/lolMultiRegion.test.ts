import { describe, expect, it, vi } from 'vitest';
import {
  createLolRiotProvider,
  OFFICIAL_RIOT_LEAGUE_SLUGS,
} from '../src/providers/lol/riotProvider.js';
import {
  ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES,
  getLeaguepediaTeamNames,
  getRiotTeamSlug,
  resolveLolTeamId,
} from '../src/providers/lol/teamMapper.js';

describe('Multi-region LoL Esports expansion (LCK, LPL, LEC, LCS)', () => {
  it('maps LPL, LEC, and LCS teams consistently across Riot and Leaguepedia identifiers', () => {
    expect(resolveLolTeamId('BLG', 'Bilibili Gaming')).toBe('blg');
    expect(resolveLolTeamId('TES', 'Top Esports')).toBe('tes');
    expect(resolveLolTeamId('G2', 'G2 Esports')).toBe('g2');
    expect(resolveLolTeamId('MKOI', 'Movistar KOI')).toBe('mkoi');
    expect(resolveLolTeamId('TL', 'Team Liquid')).toBe('tl');
    expect(resolveLolTeamId('C9', 'Cloud9')).toBe('c9');

    expect(getRiotTeamSlug('blg')).toBe('bilibili-gaming');
    expect(getRiotTeamSlug('mkoi')).toBe('mad-lions-koi');
    expect(getRiotTeamSlug('tl')).toBe('team-liquid');

    expect(getLeaguepediaTeamNames('blg')).toContain('Bilibili Gaming');
    expect(getLeaguepediaTeamNames('g2')).toContain('G2 Esports');
    expect(getLeaguepediaTeamNames('tl')).toContain('Team Liquid');
    expect(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES).toContain('Bilibili Gaming');
    expect(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES).toContain('T1');
    expect(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES).toContain('G2 Esports');
    expect(ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES).toContain('Cloud9');
  });

  it('discovers schedules across LCK, LPL, LEC, LCS, and Worlds when present in Riot API', async () => {
    expect(OFFICIAL_RIOT_LEAGUE_SLUGS).toEqual([
      'lck',
      'lpl',
      'lec',
      'lcs',
      'lta_n',
      'first_stand',
      'msi',
      'worlds',
    ]);

    const fetcher = vi.fn(async (url: string) => {
      if (url.includes('getLeagues')) {
        return {
          data: {
            leagues: [
              { id: '1', slug: 'lck', name: 'LCK' },
              { id: '2', slug: 'lpl', name: 'LPL' },
              { id: '3', slug: 'lec', name: 'LEC' },
              { id: '4', slug: 'lcs', name: 'LCS' },
              { id: '5', slug: 'worlds', name: 'Worlds' },
            ],
          },
        };
      }
      if (url.includes('leagueId=2')) {
        return {
          data: {
            schedule: {
              events: [
                {
                  startTime: '2026-11-08T12:00:00Z',
                  state: 'unstarted',
                  type: 'match',
                  blockName: 'Playoffs',
                  match: {
                    id: 'lpl-1',
                    strategy: { count: 5 },
                    teams: [
                      { name: 'Bilibili Gaming', code: 'BLG' },
                      { name: 'Top Esports', code: 'TES' },
                    ],
                  },
                },
              ],
            },
          },
        };
      }
      if (url.includes('leagueId=3')) {
        return {
          data: {
            schedule: {
              events: [
                {
                  startTime: '2026-11-08T18:00:00Z',
                  state: 'unstarted',
                  type: 'match',
                  blockName: 'Finals',
                  match: {
                    id: 'lec-1',
                    strategy: { count: 5 },
                    teams: [
                      { name: 'G2 Esports', code: 'G2' },
                      { name: 'Fnatic', code: 'FNC' },
                    ],
                  },
                },
              ],
            },
          },
        };
      }
      return { data: { schedule: { events: [] } } };
    });

    const provider = createLolRiotProvider({
      apiKey: 'test-key',
      fetcher,
      nowProvider: () => new Date('2026-11-07T00:00:00Z'),
    });

    const matches = await provider.fetchSchedule(7);
    expect(matches).toHaveLength(2);
    expect(matches[0]?.homeTeamId).toBe('blg');
    expect(matches[0]?.awayTeamId).toBe('tes');
    expect(matches[1]?.homeTeamId).toBe('g2');
    expect(matches[1]?.awayTeamId).toBe('fnc');
  });
});
