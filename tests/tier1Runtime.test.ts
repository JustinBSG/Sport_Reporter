import fs from 'node:fs';
import path from 'node:path';
import { Writable } from 'node:stream';
import type Database from 'better-sqlite3';
import pino from 'pino';
import { describe, expect, it } from 'vitest';
import type { AppConfig } from '../src/config/env.js';
import type { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import type { HealthRepository } from '../src/db/health.js';
import type { MatchRepository } from '../src/db/matches.js';
import type { SettingsRepository } from '../src/db/repositories.js';
import type { SubscriptionRepository } from '../src/db/subscriptions.js';
import { createDiscordBot } from '../src/discord/client.js';
import type { LeagueProvider } from '../src/domain/types.js';

interface CapturedLogEntry {
  level: number;
  msg: string;
  [key: string]: unknown;
}

function createCapturingDebugLogger() {
  const entries: CapturedLogEntry[] = [];
  const dest = new Writable({
    write(chunk, _encoding, callback) {
      const text = chunk.toString('utf8');
      for (const line of text.split(/\r?\n/)) {
        if (!line.trim()) continue;
        entries.push(JSON.parse(line) as CapturedLogEntry);
      }
      callback();
    },
  });
  const logger = pino({ level: 'debug', base: { service: 'sport-reporter' } }, dest);
  return { logger, entries };
}

function createStubProvider(name: string, leagueCode: LeagueProvider['leagueCode']): LeagueProvider {
  return {
    name,
    leagueCode,
    fetchSchedule: async () => [],
    fetchActiveMatches: async () => [],
    fetchPreGameRoster: async () => {
      throw new Error('unused');
    },
  };
}

const ZEROED_CACHE_MANAGERS = [
  'MessageManager',
  'GuildEmojiManager',
  'GuildStickerManager',
  'GuildInviteManager',
  'GuildBanManager',
  'PresenceManager',
  'ReactionManager',
  'ReactionUserManager',
  'VoiceStateManager',
  'StageInstanceManager',
  'ThreadManager',
  'GuildScheduledEventManager',
  'AutoModerationRuleManager',
  'BaseGuildEmojiManager',
] as const;

const REVEAL_MODULES = [
  { file: 'nbaReveal.js', prefix: 'nba_reveal:' },
  { file: 'eplReveal.js', prefix: 'epl_reveal:' },
  { file: 'lolReveal.js', prefix: 'lol_reveal:' },
  { file: 'valorantReveal.js', prefix: 'valorant_reveal:' },
  { file: 'cs2Reveal.js', prefix: 'cs2_reveal:' },
] as const;

describe('Tier 1 runtime optimizations', () => {
  it('logs idle normal active polls at debug level instead of info level', async () => {
    const { logger, entries } = createCapturingDebugLogger();
    const evaluator = {
      hasFastPollMatch: () => false,
      hasClosingNbaMatch: () => false,
      syncSchedule: async () => 0,
      evaluateActiveMatches: async () => ({ preGameSent: 0, finalSent: 0 }),
    } as unknown as MatchEvaluator;

    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [createStubProvider('espn-nba', 'nba')],
      evaluator,
      logger,
    });

    await scheduler.runActivePoll();

    expect(
      entries.some(
        (e) =>
          e.level === 20 &&
          e.operation === 'active_poll' &&
          e.pollingMode === 'normal' &&
          e.status === 'ok' &&
          e.providersFailed === 0 &&
          e.preGameSent === 0 &&
          e.finalSent === 0
      )
    ).toBe(true);
    expect(entries.some((e) => e.level === 30 && e.operation === 'active_poll')).toBe(false);
  });

  it('keeps active poll logs at info level for fast-closing polls, sent alerts, and failures', async () => {
    const { logger, entries } = createCapturingDebugLogger();
    let fastMode = true;
    let preGameSent = 0;
    let finalSent = 0;
    let shouldFail = false;

    const evaluator = {
      hasFastPollMatch: () => fastMode,
      hasClosingNbaMatch: () => false,
      syncSchedule: async () => 0,
      evaluateActiveMatches: async () => {
        if (shouldFail) {
          throw new Error('poll boom');
        }
        return { preGameSent, finalSent };
      },
    } as unknown as MatchEvaluator;

    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [createStubProvider('espn-nba', 'nba')],
      evaluator,
      logger,
    });

    // Fast-closing poll with zero alerts and zero failures
    await scheduler.runActivePoll();
    expect(
      entries.some(
        (e) =>
          e.level === 30 &&
          e.operation === 'active_poll' &&
          e.pollingMode === 'fast-closing' &&
          e.preGameSent === 0 &&
          e.finalSent === 0 &&
          e.providersFailed === 0
      )
    ).toBe(true);

    // Normal poll with preGameSent > 0
    entries.length = 0;
    fastMode = false;
    preGameSent = 1;
    await scheduler.runActivePoll();
    expect(
      entries.some(
        (e) =>
          e.level === 30 &&
          e.operation === 'active_poll' &&
          e.pollingMode === 'normal' &&
          e.preGameSent === 1
      )
    ).toBe(true);

    // Normal poll with finalSent > 0
    entries.length = 0;
    preGameSent = 0;
    finalSent = 1;
    await scheduler.runActivePoll();
    expect(
      entries.some(
        (e) =>
          e.level === 30 &&
          e.operation === 'active_poll' &&
          e.pollingMode === 'normal' &&
          e.finalSent === 1
      )
    ).toBe(true);

    // Normal poll with failure
    entries.length = 0;
    finalSent = 0;
    shouldFail = true;
    await scheduler.runActivePoll();
    expect(
      entries.some(
        (e) =>
          e.level === 30 &&
          e.operation === 'active_poll' &&
          e.pollingMode === 'normal' &&
          e.status === 'failed' &&
          e.providersFailed === 1
      )
    ).toBe(true);
  });

  it('zeroes all unused discord.js caches on the created client', async () => {
    const { logger } = createCapturingDebugLogger();
    const bot = createDiscordBot({
      config: {
        discordBotToken: 'test-token',
        discordClientId: '1234567890',
        discordGuildId: '0987654321',
      } as AppConfig,
      db: {} as Database.Database,
      repo: {} as SettingsRepository,
      subRepo: {} as SubscriptionRepository,
      healthRepo: {} as HealthRepository,
      matchRepo: {} as MatchRepository,
      logger,
    });

    try {
      const makeCache = bot.client.options.makeCache as (
        managerType: { name: string },
        holds: unknown,
        manager: { name: string }
      ) => { maxSize?: number };
      for (const managerName of ZEROED_CACHE_MANAGERS) {
        const cache = makeCache({ name: managerName }, undefined, { name: managerName });
        expect(cache.maxSize, `${managerName} should have maxSize 0`).toBe(0);
      }
    } finally {
      await bot.stop();
    }
  });

  it('lazy-loads all five reveal handlers instead of statically importing them', () => {
    const clientSource = fs.readFileSync(
      path.resolve(process.cwd(), 'src/discord/client.ts'),
      'utf8'
    );

    const staticValueImports = clientSource.match(
      /^import\s+(?!type\b)[^;]*from\s+['"]\.\/interactions\/(?:nba|epl|lol|valorant|cs2)Reveal\.js['"];/gm
    );
    expect(staticValueImports).toBeNull();

    for (const { file, prefix } of REVEAL_MODULES) {
      expect(clientSource).toContain(`'${prefix}'`);
      expect(clientSource).toContain(`await import('./interactions/${file}')`);
    }
  });
});
