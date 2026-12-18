import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator, parseEplMatchMinute } from '../src/core/matchEvaluator.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { SettingsRepository } from '../src/db/repositories.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Adaptive Fast-Closing EPL Polling (75\'+ / Stoppage Time / FINAL_PENDING)', () => {
  it('switches AdaptiveScheduler from normal (2.5m) to fast-closing (25s) only from 75\'+ or FINAL_PENDING', async () => {
    expect(parseEplMatchMinute("78'")).toBe(78);
    expect(parseEplMatchMinute("90'+3'")).toBe(90);
    expect(parseEplMatchMinute("45'+2'")).toBe(45);
    expect(parseEplMatchMinute('')).toBeNull();

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const logger = createLogger('silent');
    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, { sendEmbed: async () => null }, logger);
    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [],
      evaluator,
      logger,
    });

    db.prepare(
      `INSERT INTO subscriptions (guild_id, league_code, external_team_id, canonical_name, added_by_id, added_by_name, created_at)
       VALUES (?, ?, ?, ?, ?, ?, ?)`
    ).run('guild-1', 'epl', '359', 'Arsenal', 'u1', 'Justin', '2026-12-12T00:00:00Z');

    matchRepo.upsertScheduledMatch(
      {
        leagueCode: 'epl',
        source: 'espn-epl',
        externalMatchId: '401878746',
        dedupKey: 'epl:401878746',
        tournamentName: 'English Premier League',
        homeTeamId: '359',
        awayTeamId: '349',
        homeName: 'Arsenal',
        awayName: 'AFC Bournemouth',
        scheduledStartUtc: '2026-12-13T14:00:00Z',
        status: 'IN_PROGRESS',
      },
      'IN_PROGRESS'
    );

    const setState = (state: 'IN_PROGRESS' | 'FINAL_PENDING', period: number, displayClock: string) => {
      matchRepo.updateMatchState(
        'epl:401878746',
        state,
        state === 'FINAL_PENDING' ? 1 : 0,
        JSON.stringify({ period, displayClock }),
        '2026-12-13T15:00:00Z'
      );
    };

    // First half & 60' stay normal (2.5m)
    setState('IN_PROGRESS', 1, "35'");
    expect(scheduler.getPollingMode()).toBe('normal');

    setState('IN_PROGRESS', 1, "45'+4'");
    expect(scheduler.getPollingMode()).toBe('normal');

    setState('IN_PROGRESS', 2, "60'");
    expect(scheduler.getPollingMode()).toBe('normal');

    // 75'+, 90'+3', Extra Time, and FINAL_PENDING switch to fast-closing (25s)
    setState('IN_PROGRESS', 2, "75'");
    expect(evaluator.hasClosingEplMatch('guild-1')).toBe(true);
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    setState('IN_PROGRESS', 2, "88'");
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    setState('IN_PROGRESS', 2, "90'+3'");
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    setState('FINAL_PENDING', 2, 'FT');
    expect(scheduler.getPollingMode()).toBe('fast-closing');

    // Confirmed FINAL_SENT returns to normal
    matchRepo.updateMatchState('epl:401878746', 'FINAL_SENT', 2, '{}', '2026-12-13T16:00:00Z');
    expect(scheduler.getPollingMode()).toBe('normal');

    db.close();
  });
});
