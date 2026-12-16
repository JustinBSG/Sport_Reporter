import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, type EmbedSender } from '../src/core/matchEvaluator.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import type { TrackedMatchRecord } from '../src/domain/types.js';
import { createEspnEplProvider } from '../src/providers/espn/espnProvider.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');
const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

function readJsonFixture(name: string): unknown {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES_DIR, name), 'utf8')) as unknown;
}

describe('ESPN English Premier League provider', () => {
  it('parses scheduled, halftime in-progress, postponed, and draw full-time matches', async () => {
    const scoreboard = readJsonFixture('espn-epl-scoreboard.json');
    const provider = createEspnEplProvider(
      vi.fn(async () => scoreboard),
      () => new Date('2026-12-15T00:00:00Z')
    );

    const matches = await provider.fetchSchedule(1);
    expect(matches).toHaveLength(4);

    expect(matches.find((m) => m.externalMatchId === '401879205')?.status).toBe('SCHEDULED');
    expect(matches.find((m) => m.externalMatchId === '401879207')?.status).toBe('IN_PROGRESS');
    expect(matches.find((m) => m.externalMatchId === '401879208')?.status).toBe('POSTPONED');

    const drawMatch = matches.find((m) => m.externalMatchId === '401879206');
    expect(drawMatch?.status).toBe('FINAL');
    expect(drawMatch?.result).toEqual({
      homeScore: 2,
      awayScore: 2,
      winnerTeamId: null,
      winnerName: null,
      isDraw: true,
    });
  });

  it('extracts Confirmed Starting XI with formations and handles unavailable pre-release rosters', async () => {
    const summary = readJsonFixture('espn-epl-summary.json');
    const tracked: TrackedMatchRecord = {
      id: 1,
      leagueCode: 'epl',
      source: 'espn-epl',
      externalMatchId: '401879205',
      dedupKey: 'epl:401879205',
      tournamentName: 'English Premier League',
      homeTeamId: '359',
      awayTeamId: '364',
      homeName: 'Arsenal',
      awayName: 'Liverpool',
      scheduledStartUtc: '2026-12-15T19:30:00Z',
      status: 'SCHEDULED',
      finalConfirmCount: 0,
      lastPayloadJson: '{}',
      updatedAt: '2026-12-15T00:00:00Z',
    };

    const confirmedProvider = createEspnEplProvider(vi.fn(async () => summary));
    const confirmed = await confirmedProvider.fetchPreGameRoster(tracked);
    expect(confirmed.quality).toBe('confirmed');
    expect(confirmed.home.formation).toBe('4-3-3');
    expect(confirmed.home.players).toHaveLength(11);
    expect(confirmed.away.formation).toBe('4-2-3-1');
    expect(confirmed.away.players).toHaveLength(11);

    const unreleasedProvider = createEspnEplProvider(
      vi.fn(async () => ({
        rosters: [
          { homeAway: 'home', team: { id: '359', displayName: 'Arsenal' } },
          { homeAway: 'away', team: { id: '364', displayName: 'Liverpool' } },
        ],
      }))
    );
    const unavailable = await unreleasedProvider.fetchPreGameRoster(tracked);
    expect(unavailable.quality).toBe('unavailable');
  });

  it('runs end-to-end EPL evaluation for Starting XI and draw spoiler alerts', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
    settingsRepo.setDefaultChannel('guild-1', 'chan-epl', 'Justin');

    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'epl',
      externalTeamId: '360',
      canonicalName: 'Manchester United',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const sent: Array<{ title: string; description: string }> = [];
    const sender: EmbedSender = {
      sendEmbed: vi.fn(async (_channelId, embed) => {
        const json = embed.toJSON();
        sent.push({ title: json.title ?? '', description: json.description ?? '' });
        return `msg-${sent.length}`;
      }),
    };

    const scoreboard = readJsonFixture('espn-epl-scoreboard.json');
    const summary = readJsonFixture('espn-epl-summary.json');
    const provider = createEspnEplProvider(
      async (url) => (url.includes('summary') ? summary : scoreboard),
      () => new Date('2026-12-15T00:00:00Z')
    );

    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, sender, createLogger('silent'));

    // Seed future match as scheduled, then mark it live -> final across 2 polls
    matchRepo.upsertScheduledMatch({
      leagueCode: 'epl',
      source: 'espn-epl',
      externalMatchId: '401879206',
      dedupKey: 'epl:401879206',
      tournamentName: 'English Premier League',
      homeTeamId: '360',
      awayTeamId: '363',
      homeName: 'Manchester United',
      awayName: 'Chelsea',
      scheduledStartUtc: '2026-12-14T15:00:00Z',
      status: 'IN_PROGRESS',
    });
    matchRepo.updateMatchState('epl:401879206', 'IN_PROGRESS', 0, '{}', '2026-12-14T16:40:00Z');

    // Poll 1 of FULL_TIME -> FINAL_PENDING
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-14T17:02:00Z'));
    expect(sent).toHaveLength(0);

    // Poll 2 of FULL_TIME -> sends spoiler-safe draw card
    await evaluator.evaluateActiveMatches('guild-1', provider, new Date('2026-12-14T17:05:00Z'));
    expect(sent).toHaveLength(1);
    expect(sent[0]?.title).toBe(
      '⚽ [English Premier League] Manchester United vs Chelsea — Final Result'
    );
    expect(sent[0]?.description).toContain('||Draw — Manchester United 2 - 2 Chelsea||');

    db.close();
  });
});
