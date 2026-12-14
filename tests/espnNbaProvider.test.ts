import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import type { TrackedMatchRecord } from '../src/domain/types.js';
import { createEspnNbaProvider } from '../src/providers/espn/espnProvider.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function readJsonFixture(name: string): unknown {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES_DIR, name), 'utf8')) as unknown;
}

describe('ESPN NBA provider', () => {
  it('parses scheduled NBA Cup and final games from scoreboard fixtures', async () => {
    const scoreboard = readJsonFixture('espn-nba-scoreboard.json');
    const fetcher = vi.fn(async () => scoreboard);
    const provider = createEspnNbaProvider(fetcher, () => new Date('2026-12-15T00:00:00Z'));

    const matches = await provider.fetchSchedule(1);
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(matches).toHaveLength(2);

    const upcoming = matches.find((m) => m.externalMatchId === '401910104');
    expect(upcoming?.tournamentName).toBe('NBA Cup');
    expect(upcoming?.status).toBe('SCHEDULED');
    expect(upcoming?.homeTeamId).toBe('13');
    expect(upcoming?.awayTeamId).toBe('2');

    const final = matches.find((m) => m.externalMatchId === '401910098');
    expect(final?.status).toBe('FINAL');
    expect(final?.result).toEqual({
      homeScore: 118,
      awayScore: 111,
      winnerTeamId: '14',
      winnerName: 'Miami Heat',
      isDraw: false,
    });
  });

  it('extracts confirmed Starting 5 from NBA summary and handles fallback when starters are not flagged', async () => {
    const summary = readJsonFixture('espn-nba-summary.json');
    const trackedMatch: TrackedMatchRecord = {
      id: 1,
      leagueCode: 'nba',
      source: 'espn-nba',
      externalMatchId: '401910104',
      dedupKey: 'nba:401910104',
      tournamentName: 'NBA Cup',
      homeTeamId: '13',
      awayTeamId: '2',
      homeName: 'Los Angeles Lakers',
      awayName: 'Boston Celtics',
      scheduledStartUtc: '2026-12-15T03:00:00Z',
      status: 'SCHEDULED',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-15T00:00:00Z',
    };

    const confirmedProvider = createEspnNbaProvider(vi.fn(async () => summary));
    const confirmedRoster = await confirmedProvider.fetchPreGameRoster(trackedMatch);
    expect(confirmedRoster.quality).toBe('confirmed');
    expect(confirmedRoster.home.players).toHaveLength(5);
    expect(confirmedRoster.away.players).toHaveLength(5);

    const unconfirmedProvider = createEspnNbaProvider(
      vi.fn(async () => ({
        boxscore: {
          players: [
            {
              team: { id: '13', displayName: 'Los Angeles Lakers' },
              statistics: [
                {
                  athletes: [
                    { starter: false, athlete: { displayName: 'LeBron James' } },
                  ],
                },
              ],
            },
          ],
        },
      }))
    );
    const fallbackRoster = await unconfirmedProvider.fetchPreGameRoster(trackedMatch);
    expect(fallbackRoster.quality).toBe('expected');
    expect(fallbackRoster.home.players[0]?.name).toBe('LeBron James');
  });

  it('rejects malformed ESPN scoreboard payloads via Zod', async () => {
    const provider = createEspnNbaProvider(vi.fn(async () => ({ events: [{ bad: true }] })));
    await expect(provider.fetchSchedule(1)).rejects.toThrow();
  });
});
