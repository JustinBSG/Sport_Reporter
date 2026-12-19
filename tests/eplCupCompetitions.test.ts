import { describe, expect, it, vi } from 'vitest';
import { getLeagueBranding } from '../src/core/leagueBranding.js';
import type { TrackedMatchRecord } from '../src/domain/types.js';
import {
  createEspnEplProvider,
  inferEplCompetitionSlug,
} from '../src/providers/espn/espnProvider.js';

function makeScoreboardEvent(opts: {
  id: string;
  homeId: string;
  homeName: string;
  awayId: string;
  awayName: string;
}) {
  return {
    id: opts.id,
    date: '2026-12-16T20:00Z',
    status: {
      period: 0,
      displayClock: "0'",
      type: { name: 'STATUS_SCHEDULED', state: 'pre' as const, completed: false },
    },
    competitions: [
      {
        competitors: [
          {
            homeAway: 'home' as const,
            team: { id: opts.homeId, displayName: opts.homeName },
          },
          {
            homeAway: 'away' as const,
            team: { id: opts.awayId, displayName: opts.awayName },
          },
        ],
      },
    ],
  };
}

describe('EPL Cup Competitions (UCL, FA Cup, Carabao Cup)', () => {
  it('tracks UCL, FA Cup, and Carabao Cup matches involving EPL clubs while filtering non-EPL ties and isolating cup errors', async () => {
    const requestedUrls: string[] = [];
    const fetcher = vi.fn(async (url: string) => {
      requestedUrls.push(url);
      if (url.includes('/soccer/uefa.champions/scoreboard')) {
        return {
          events: [
            makeScoreboardEvent({
              id: 'ucl-ars',
              homeId: '359',
              homeName: 'Arsenal',
              awayId: '86',
              awayName: 'Real Madrid',
            }),
            makeScoreboardEvent({
              id: 'ucl-nonepl',
              homeId: '83',
              homeName: 'Barcelona',
              awayId: '132',
              awayName: 'Bayern Munich',
            }),
          ],
        };
      }
      if (url.includes('/soccer/eng.fa/scoreboard')) {
        return {
          events: [
            makeScoreboardEvent({
              id: 'fa-liv',
              homeId: '364',
              homeName: 'Liverpool',
              awayId: '9999',
              awayName: 'Plymouth Argyle',
            }),
          ],
        };
      }
      if (url.includes('/soccer/eng.league_cup/scoreboard')) {
        throw new Error('Temporary 503 on Carabao Cup endpoint');
      }
      return {
        events: [
          makeScoreboardEvent({
            id: 'epl-1',
            homeId: '359',
            homeName: 'Arsenal',
            awayId: '349',
            awayName: 'AFC Bournemouth',
          }),
        ],
      };
    });

    const provider = createEspnEplProvider(fetcher, () => new Date('2026-12-16T12:00:00Z'));
    const matches = await provider.fetchSchedule(1);

    expect(matches.map((m) => m.externalMatchId)).toEqual(['epl-1', 'ucl-ars', 'fa-liv']);
    const uclMatch = matches.find((m) => m.externalMatchId === 'ucl-ars');
    const faMatch = matches.find((m) => m.externalMatchId === 'fa-liv');

    expect(uclMatch?.tournamentName).toBe('UEFA Champions League');
    expect(uclMatch?.competitionSlug).toBe('uefa.champions');
    expect(faMatch?.tournamentName).toBe('FA Cup');
    expect(faMatch?.competitionSlug).toBe('eng.fa');
    expect(getLeagueBranding(undefined, 'UEFA Champions League').leagueCode).toBe('epl');
    expect(getLeagueBranding(undefined, 'Carabao Cup').leagueCode).toBe('epl');

    // Roster lookup hits the matching cup summary endpoint
    expect(inferEplCompetitionSlug('Carabao Cup')).toBe('eng.league_cup');
    const trackedCup: TrackedMatchRecord = {
      id: 10,
      leagueCode: 'epl',
      source: 'espn-epl',
      externalMatchId: 'ucl-ars',
      dedupKey: 'epl:ucl-ars',
      tournamentName: 'UEFA Champions League',
      homeTeamId: '359',
      awayTeamId: '86',
      homeName: 'Arsenal',
      awayName: 'Real Madrid',
      scheduledStartUtc: '2026-12-16T20:00:00Z',
      status: 'SCHEDULED',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-16T12:00:00Z',
    };

    requestedUrls.length = 0;
    const active = await provider.fetchActiveMatches([trackedCup]);
    expect(active.map((m) => m.externalMatchId)).toEqual(['ucl-ars']);
    expect(requestedUrls).toHaveLength(2);
    expect(requestedUrls.every((url) => url.includes('/uefa.champions/scoreboard'))).toBe(true);

    requestedUrls.length = 0;
    await provider.fetchActiveMatches([{ ...trackedCup, tournamentName: 'English Premier League' }]);
    expect(requestedUrls).toHaveLength(2);
    expect(requestedUrls.every((url) => url.includes('/eng.1/scoreboard'))).toBe(true);

    const rosterFetcher = vi.fn(async () => ({ rosters: [] }));
    const rosterProvider = createEspnEplProvider(rosterFetcher);
    await rosterProvider.fetchPreGameRoster(trackedCup);
    expect(rosterFetcher).toHaveBeenCalledWith(
      expect.stringContaining('/soccer/uefa.champions/summary?event=ucl-ars')
    );
  });

  it('bounds parallel requests while fetching every date and competition', async () => {
    let active = 0;
    let peak = 0;
    const fetcher = vi.fn(async () => {
      peak = Math.max(peak, ++active);
      await Promise.resolve();
      active--;
      return { events: [] };
    });
    await createEspnEplProvider(fetcher).fetchSchedule(14);
    expect(fetcher).toHaveBeenCalledTimes(56);
    expect(peak).toBe(8);
  });
});
