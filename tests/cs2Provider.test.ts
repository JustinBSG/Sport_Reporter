import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import type { CanonicalMatch, LeagueProvider, TrackedMatchRecord } from '../src/domain/types.js';
import { createCs2HybridProvider } from '../src/providers/cs2/cs2HybridProvider.js';
import { parseDust2MatchListHtml } from '../src/providers/cs2/dust2Provider.js';
import { parseLiquipediaMatchesHtml } from '../src/providers/cs2/liquipediaProvider.js';

function makeMatch(overrides: Partial<CanonicalMatch> = {}): CanonicalMatch {
  return {
    leagueCode: 'cs2',
    source: 'cs2-dust2',
    externalMatchId: 'dust2:2400796',
    dedupKey: 'cs2:furia_vs_navi:83200',
    tournamentName: 'PGL Major Singapore 2026',
    homeTeamId: 'navi',
    awayTeamId: 'furia',
    homeName: 'Natus Vincere',
    awayName: 'FURIA',
    scheduledStartUtc: '2026-12-13T10:45:00.000Z',
    status: 'SCHEDULED',
    ...overrides,
  };
}

describe('CS2 providers (Dust2.us, Liquipedia, and hybrid failover)', () => {
  it('parses Dust2.us upcoming and results lists and filters TBD matches', () => {
    const upcomingHtml = `
      <div class="match text-ellipsis " data-item-entry-time="1797843600000">
        <a href="/matches/2401111/navi-vs-furia" class="match-time-info"></a>
        <div class="match-team-name text-ellipsis">Natus Vincere</div>
        <div class="match-team-name text-ellipsis">FURIA</div>
        <a href="/matches/2401111/navi-vs-furia" class="match-event"><img alt="IEM Cologne 2026"></a>
      </div>
      <div class="match text-ellipsis " data-item-entry-time="1797847200000">
        <a href="/matches/2401112/tbd-vs-furia" class="match-time-info"></a>
        <div class="match-team-name text-ellipsis">TBD</div>
        <div class="match-team-name text-ellipsis">FURIA</div>
        <a href="/matches/2401112/tbd-vs-furia" class="match-event"><img alt="IEM Cologne 2026"></a>
      </div>`;
    const upcoming = parseDust2MatchListHtml(upcomingHtml, 'upcoming');
    expect(upcoming).toHaveLength(1);
    expect(upcoming[0]?.externalMatchId).toBe('dust2:2401111');
    expect(upcoming[0]?.homeTeamId).toBe('navi');
    expect(upcoming[0]?.awayTeamId).toBe('furia');
    expect(upcoming[0]?.status).toBe('SCHEDULED');

    const resultsHtml = `
      <div class="match text-ellipsis team-2-won" data-item-entry-time="1797158700000">
        <a href="/matches/2400796/natus-vincere-vs-furia" class="match-time-info"></a>
        <div class="match-team-name text-ellipsis">Natus Vincere</div>
        <div class="match-team-name text-ellipsis">FURIA</div>
        <div class="match-results">
          <a class="match-team match-result team-1">1</a>
          <a class="match-team match-result team-2">3</a>
        </div>
        <a href="/matches/2400796/natus-vincere-vs-furia" class="match-event"><img alt="PGL Major Singapore 2026"></a>
      </div>`;
    const results = parseDust2MatchListHtml(resultsHtml, 'results');
    expect(results).toHaveLength(1);
    expect(results[0]?.status).toBe('FINAL');
    expect(results[0]?.result).toEqual({
      homeScore: 1,
      awayScore: 3,
      winnerTeamId: 'furia',
      winnerName: 'FURIA',
      isDraw: false,
    });
  });

  it('parses Liquipedia:Matches HTML with escaped underscores into upcoming and finished matches', () => {
    const lpHtml = `
      <div data-match-ticker-type="upcoming">
        <div class="match-ticker-card" data-match-timestamp="1797852600">
          <div class="match-ticker-card&#95;&#95;header-info">Playoffs - Bo3</div>
          <div class="match-ticker-card&#95;&#95;opponent"><div class="team-name">MOUZ</div><div class="match-ticker-card&#95;&#95;opponent-score"></div></div>
          <div class="match-ticker-card&#95;&#95;opponent"><div class="team-name">Vitality</div><div class="match-ticker-card&#95;&#95;opponent-score"></div></div>
          <div class="match-ticker-card-tournament-name">BLAST Rivals</div>
        </div>
      </div>
      <div data-match-ticker-type="recent">
        <div class="match-ticker-card" data-match-timestamp="1797806400">
          <div class="match-ticker-card&#95;&#95;header-info">Bo3</div>
          <div class="match-ticker-card&#95;&#95;opponent winner"><div class="team-name">Natus Vincere</div><div class="match-ticker-card&#95;&#95;opponent-score">2</div></div>
          <div class="match-ticker-card&#95;&#95;opponent"><div class="team-name">G2</div><div class="match-ticker-card&#95;&#95;opponent-score">0</div></div>
          <div class="match-ticker-card-tournament-name">IEM Beijing</div>
        </div>
      </div>`;
    const matches = parseLiquipediaMatchesHtml(lpHtml);
    expect(matches).toHaveLength(2);
    const finished = matches.find((m) => m.status === 'FINAL');
    expect(finished?.homeTeamId).toBe('navi');
    expect(finished?.awayTeamId).toBe('g2');
    expect(finished?.result?.winnerTeamId).toBe('navi');
    expect(finished?.result?.homeScore).toBe(2);
    const upcoming = matches.find((m) => m.status === 'SCHEDULED');
    expect(upcoming?.homeTeamId).toBe('mouz');
    expect(upcoming?.awayTeamId).toBe('vitality');
  });

  it('merges Dust2 with priority, fails over after 3 consecutive Dust2 errors, and recovers', async () => {
    const dust2Match = makeMatch({ source: 'cs2-dust2', externalMatchId: 'dust2:100' });
    const lpOverlap = makeMatch({ source: 'cs2-liquipedia', externalMatchId: 'lp:overlap' });
    const lpOnly = makeMatch({
      source: 'cs2-liquipedia',
      externalMatchId: 'lp:only',
      dedupKey: 'cs2:mouz_vs_vitality:83201',
      homeTeamId: 'mouz',
      awayTeamId: 'vitality',
      homeName: 'MOUZ',
      awayName: 'Vitality',
    });

    let failDust2 = false;
    const dust2Provider: LeagueProvider = {
      name: 'cs2-dust2',
      leagueCode: 'cs2',
      fetchSchedule: async () => {
        if (failDust2) throw new Error('Dust2 503');
        return [dust2Match];
      },
      fetchActiveMatches: async () => {
        if (failDust2) throw new Error('Dust2 503');
        return [dust2Match];
      },
      fetchPreGameRoster: async (m: TrackedMatchRecord) => ({
        quality: 'unavailable',
        home: { teamId: m.homeTeamId, teamName: m.homeName, players: [] },
        away: { teamId: m.awayTeamId, teamName: m.awayName, players: [] },
      }),
    };
    const lpProvider: LeagueProvider = {
      name: 'cs2-liquipedia',
      leagueCode: 'cs2',
      fetchSchedule: async () => [lpOverlap, lpOnly],
      fetchActiveMatches: async () => [lpOverlap, lpOnly],
      fetchPreGameRoster: vi.fn(async (m: TrackedMatchRecord) => ({
        quality: 'expected',
        home: { teamId: m.homeTeamId, teamName: m.homeName, players: [{ name: 'b1t' }] },
        away: { teamId: m.awayTeamId, teamName: m.awayName, players: [{ name: 'FalleN' }] },
      })),
    };

    const hybrid = createCs2HybridProvider({
      dust2Provider,
      liquipediaProvider: lpProvider,
      logger: createLogger('silent'),
      failoverThreshold: 3,
      liquipediaActivePollCooldownMs: 0,
    });

    const merged = await hybrid.fetchSchedule(7);
    expect(merged).toHaveLength(2);
    expect(merged.find((m) => m.dedupKey === dust2Match.dedupKey)?.source).toBe('cs2-dust2');
    expect(merged.find((m) => m.dedupKey === lpOnly.dedupKey)?.source).toBe('cs2-liquipedia');

    failDust2 = true;
    await hybrid.fetchSchedule(7);
    await hybrid.fetchSchedule(7);
    expect(hybrid.isDust2Degraded()).toBe(false);
    await hybrid.fetchSchedule(7);
    expect(hybrid.isDust2Degraded()).toBe(true);
    expect(hybrid.getConsecutiveDust2Failures()).toBe(3);

    failDust2 = false;
    await hybrid.fetchSchedule(7);
    expect(hybrid.isDust2Degraded()).toBe(false);

    const roster = await hybrid.fetchPreGameRoster({
      ...dust2Match,
      id: 1,
      status: 'SCHEDULED',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-13T10:00:00.000Z',
    });
    expect(roster.quality).toBe('expected');
    expect(roster.home.players[0]?.name).toBe('b1t');
  });
});
