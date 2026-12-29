import path from 'node:path';
import { Writable } from 'node:stream';
import type { EmbedBuilder } from 'discord.js';
import pino from 'pino';
import { describe, expect, it, vi } from 'vitest';
import { runCs2NewsDigest, runCs2RosterWatch } from '../src/core/cs2NewsDigest.js';
import { runEplNewsDigest, runEplTransferWatch } from '../src/core/eplNewsDigest.js';
import { runLolNewsDigest, runLolTradeWatch } from '../src/core/lolNewsDigest.js';
import type { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { runNbaNewsDigest, runNbaTradeWatch } from '../src/core/nbaNewsDigest.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { runValorantNewsDigest, runValorantRosterWatch } from '../src/core/valorantNewsDigest.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import type { LeagueProvider } from '../src/domain/types.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

interface CapturedLogEntry {
  level: number;
  msg: string;
  [key: string]: unknown;
}

function createCapturingInfoLogger() {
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
  const logger = pino({ level: 'info', base: { service: 'sport-reporter' } }, dest);
  return { logger, entries };
}

async function createTestHarness() {
  const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
  const settingsRepo = new SettingsRepository(db);
  const subRepo = new SubscriptionRepository(db);
  const matchRepo = new MatchRepository(db);
  const newsRepo = new NewsRepository(db);
  subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
  settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
  const sent: EmbedBuilder[] = [];
  const dispatcher = {
    sendEmbed: vi.fn(async (_ch: string, embed: EmbedBuilder) => {
      sent.push(embed);
      return `m${sent.length}`;
    }),
  };
  const { logger, entries } = createCapturingInfoLogger();
  return { db, settingsRepo, subRepo, matchRepo, newsRepo, dispatcher, logger, entries };
}

describe('Info-level operation result logging (Railway LOG_LEVEL=info)', () => {
  it('logs skipped, zero-item, all-failed, and dispatched outcomes for all 5 hourly trade/roster watches', async () => {
    const h = await createTestHarness();
    const now = new Date('2026-12-30T03:00:00Z');
    const publishedAt = '2026-12-30T02:15:00Z';

    // 1. Zero tracked teams -> info skipped logs across all 5 hourly watches
    await Promise.all([
      runNbaTradeWatch({ guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchShamsBreaking: async () => [], fetchTransactions: async () => [] }),
      runEplTransferWatch({ guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchConfirmedTransfers: async () => [], fetchLeagueTransferNews: async () => [], fetchGoogleNews: async () => [] }),
      runLolTradeWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchLeagueRosterNews: async () => [], fetchGoogleNews: async () => [] }),
      runValorantRosterWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchLeagueRosterNews: async () => [], fetchGoogleNews: async () => [] }),
      runCs2RosterWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchHltvRss: async () => [], fetchLeagueRosterNews: async () => [], fetchGoogleNews: async () => [] }),
    ]);

    for (const streamKey of ['nba:trade_watch', 'epl:transfer_watch', 'lol:trade_watch', 'valorant:roster_watch', 'cs2:roster_watch']) {
      expect(
        h.entries.some(
          (e) => e.level === 30 && e.streamKey === streamKey && e.status === 'skipped' && e.reason === 'no_tracked_teams'
        )
      ).toBe(true);
    }

    // Track 1 team per league
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'nba', externalTeamId: '13', canonicalName: 'Los Angeles Lakers', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'epl', externalTeamId: '359', canonicalName: 'Arsenal', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'lol', externalTeamId: 't1', canonicalName: 'T1', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'valorant', externalTeamId: 'prx', canonicalName: 'Paper Rex', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'cs2', externalTeamId: 'navi', canonicalName: 'Natus Vincere', addedById: 'u1', addedByName: 'Justin' });

    // 2. Zero new items with succeeding fetches -> info (level 30) status: 'ok', sent: false, itemCount: 0
    h.entries.length = 0;
    await Promise.all([
      runNbaTradeWatch({ guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchShamsBreaking: async () => [], fetchTransactions: async () => [] }),
      runEplTransferWatch({ guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchConfirmedTransfers: async () => [], fetchLeagueTransferNews: async () => [], fetchGoogleNews: async () => [] }),
      runLolTradeWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchLeagueRosterNews: async () => [], fetchGoogleNews: async () => [] }),
      runValorantRosterWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchLeagueRosterNews: async () => [], fetchGoogleNews: async () => [] }),
      runCs2RosterWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchHltvRss: async () => [], fetchLeagueRosterNews: async () => [], fetchGoogleNews: async () => [] }),
    ]);

    for (const streamKey of ['nba:trade_watch', 'epl:transfer_watch', 'lol:trade_watch', 'valorant:roster_watch', 'cs2:roster_watch']) {
      expect(
        h.entries.some(
          (e) => e.level === 30 && e.streamKey === streamKey && e.status === 'ok' && e.sent === false && e.itemCount === 0
        )
      ).toBe(true);
    }

    // 3. All upstream fetches fail -> warn (level 40) status: 'failed', sent: false, itemCount: 0
    const boom = async () => {
      throw new Error('upstream down');
    };
    h.entries.length = 0;
    await Promise.all([
      runNbaTradeWatch({ guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchShamsBreaking: boom, fetchTransactions: boom }),
      runEplTransferWatch({ guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchConfirmedTransfers: boom, fetchLeagueTransferNews: boom, fetchGoogleNews: boom }),
      runLolTradeWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchLeagueRosterNews: boom, fetchGoogleNews: boom }),
      runValorantRosterWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchLeagueRosterNews: boom, fetchGoogleNews: boom }),
      runCs2RosterWatch({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchHltvRss: boom, fetchLeagueRosterNews: boom, fetchGoogleNews: boom }),
    ]);

    for (const streamKey of ['nba:trade_watch', 'epl:transfer_watch', 'lol:trade_watch', 'valorant:roster_watch', 'cs2:roster_watch']) {
      expect(
        h.entries.some(
          (e) => e.level === 40 && e.streamKey === streamKey && e.status === 'failed' && e.sent === false && e.itemCount === 0
        )
      ).toBe(true);
    }

    // 4. Dispatched confirmed items -> info (level 30) status: 'ok', sent: true, itemCount > 0
    h.entries.length = 0;
    await Promise.all([
      runNbaTradeWatch({
        guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now,
        fetchShamsBreaking: async () => [{ itemKey: 'shams:1001', headline: 'Sources: Lakers sign guard', byline: 'Shams Charania', url: 'https://example.com/1', publishedAt }],
        fetchTransactions: async () => [],
      }),
      runEplTransferWatch({
        guildId: 'guild-1', subRepo: h.subRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now,
        fetchConfirmedTransfers: async () => [{ itemKey: 'epl_transfer:2001', source: 'espn_transfer', headline: 'Official: Arsenal sign defender', url: 'https://example.com/2', publishedAt }],
        fetchLeagueTransferNews: async () => [],
        fetchGoogleNews: async () => [],
      }),
      runLolTradeWatch({
        guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now,
        fetchLeagueRosterNews: async () => [{ itemKey: 'lol_gnews:1', source: 'google_news', headline: 'Official: T1 signs coach', url: 'https://example.com/3', publishedAt }],
        fetchGoogleNews: async () => [],
      }),
      runValorantRosterWatch({
        guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now,
        fetchLeagueRosterNews: async () => [{ itemKey: 'val_gnews:1', source: 'google_news', headline: 'Official: Paper Rex signs duelist', url: 'https://example.com/4', publishedAt }],
        fetchGoogleNews: async () => [],
      }),
      runCs2RosterWatch({
        guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now,
        fetchHltvRss: async () => [{ itemKey: 'cs2_hltv:1', source: 'hltv_rss', headline: 'Official: NAVI signs rifler', url: 'https://example.com/5', publishedAt }],
        fetchLeagueRosterNews: async () => [],
        fetchGoogleNews: async () => [],
      }),
    ]);

    for (const streamKey of ['nba:trade_watch', 'epl:transfer_watch', 'lol:trade_watch', 'valorant:roster_watch', 'cs2:roster_watch']) {
      expect(
        h.entries.some(
          (e) => e.level === 30 && e.streamKey === streamKey && e.status === 'ok' && e.sent === true && e.itemCount === 1
        )
      ).toBe(true);
    }

    h.db.close();
  });

  it('logs skipped and zero-item outcomes at info level for all 5 scheduled news digests', async () => {
    const h = await createTestHarness();
    const now = new Date('2026-12-30T01:00:00Z');

    await Promise.all([
      runNbaNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchTeamNews: async () => [], fetchRefereeRss: async () => [] }),
      runEplNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchTeamNews: async () => [], fetchGoogleNews: async () => [] }),
      runLolNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchGoogleNews: async () => [] }),
      runValorantNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchGoogleNews: async () => [] }),
      runCs2NewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchHltvRss: async () => [], fetchGoogleNews: async () => [] }),
    ]);

    for (const streamKey of ['nba:digest', 'epl:digest', 'lol:digest', 'valorant:digest', 'cs2:digest']) {
      expect(
        h.entries.some(
          (e) => e.level === 30 && e.streamKey === streamKey && e.status === 'skipped' && e.reason === 'no_tracked_teams'
        )
      ).toBe(true);
    }

    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'nba', externalTeamId: '13', canonicalName: 'Los Angeles Lakers', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'epl', externalTeamId: '359', canonicalName: 'Arsenal', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'lol', externalTeamId: 't1', canonicalName: 'T1', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'valorant', externalTeamId: 'prx', canonicalName: 'Paper Rex', addedById: 'u1', addedByName: 'Justin' });
    h.subRepo.addSubscription({ guildId: 'guild-1', leagueCode: 'cs2', externalTeamId: 'navi', canonicalName: 'Natus Vincere', addedById: 'u1', addedByName: 'Justin' });

    h.entries.length = 0;
    await Promise.all([
      runNbaNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchTeamNews: async () => [], fetchRefereeRss: async () => [] }),
      runEplNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchTeamNews: async () => [], fetchGoogleNews: async () => [] }),
      runLolNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchGoogleNews: async () => [] }),
      runValorantNewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchGoogleNews: async () => [] }),
      runCs2NewsDigest({ guildId: 'guild-1', subRepo: h.subRepo, matchRepo: h.matchRepo, settingsRepo: h.settingsRepo, newsRepo: h.newsRepo, dispatcher: h.dispatcher, logger: h.logger, nowProvider: () => now, fetchHltvRss: async () => [], fetchGoogleNews: async () => [] }),
    ]);

    for (const streamKey of ['nba:digest', 'epl:digest', 'lol:digest', 'valorant:digest', 'cs2:digest']) {
      expect(
        h.entries.some(
          (e) => e.level === 30 && e.streamKey === streamKey && e.status === 'ok' && e.sent === false && e.itemCount === 0
        )
      ).toBe(true);
    }

    h.db.close();
  });

  it('logs scheduler operation results for hourly trade watch, news digest, schedule sync, and active poll', async () => {
    const { logger, entries } = createCapturingInfoLogger();
    const providers: LeagueProvider[] = [
      {
        name: 'espn-nba',
        leagueCode: 'nba',
        fetchSchedule: async () => [],
        fetchActiveMatches: async () => [],
        fetchPreGameRoster: async () => {
          throw new Error('unused');
        },
      },
      {
        name: 'espn-epl',
        leagueCode: 'epl',
        fetchSchedule: async () => [],
        fetchActiveMatches: async () => [],
        fetchPreGameRoster: async () => {
          throw new Error('unused');
        },
      },
    ];

    let syncFailEpl = false;
    let pollFailMode: 'none' | 'partial' | 'all' = 'none';
    const evaluator = {
      hasFastPollMatch: () => false,
      hasClosingNbaMatch: () => false,
      syncSchedule: async (provider: LeagueProvider) => {
        if (syncFailEpl && provider.name === 'espn-epl') {
          throw new Error('sync boom');
        }
        return provider.name === 'espn-nba' ? 5 : 3;
      },
      evaluateActiveMatches: async (_guildId: string, provider: LeagueProvider) => {
        if (pollFailMode === 'all' || (pollFailMode === 'partial' && provider.name === 'espn-epl')) {
          throw new Error('poll boom');
        }
        return { preGameSent: 1, finalSent: 0 };
      },
    } as unknown as MatchEvaluator;

    let failTrade = false;
    let failDigest = false;
    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers,
      evaluator,
      logger,
      onHourlyTradeWatch: async () => {
        if (failTrade) throw new Error('trade boom');
      },
      onNewsDigest: async () => {
        if (failDigest) throw new Error('digest boom');
      },
    });

    // Hourly trade watch ok + failed
    expect(await scheduler.runHourlyTradeWatch(new Date('2026-12-30T01:00:00Z'))).toBe(true);
    failTrade = true;
    expect(await scheduler.runHourlyTradeWatch(new Date('2026-12-30T02:00:00Z'))).toBe(false);
    expect(entries.some((e) => e.level === 30 && e.operation === 'hourly_trade_watch' && e.status === 'ok')).toBe(true);
    expect(entries.some((e) => e.level === 50 && e.operation === 'hourly_trade_watch' && e.status === 'failed')).toBe(true);

    // News digest ok + failed (09:00 HKT = 01:00Z, 21:00 HKT = 13:00Z)
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-30T01:00:00Z'))).toBe(true);
    failDigest = true;
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-30T13:00:00Z'))).toBe(false);
    expect(entries.some((e) => e.level === 30 && e.operation === 'news_digest' && e.status === 'ok')).toBe(true);
    expect(entries.some((e) => e.level === 50 && e.operation === 'news_digest' && e.status === 'failed')).toBe(true);

    // Schedule sync ok + partial_failure
    await scheduler.runScheduleSync();
    syncFailEpl = true;
    await scheduler.runScheduleSync();
    expect(entries.some((e) => e.level === 30 && e.operation === 'schedule_sync' && e.status === 'ok' && e.totalSynced === 8)).toBe(true);
    expect(entries.some((e) => e.level === 30 && e.operation === 'schedule_sync' && e.status === 'partial_failure' && e.providersFailed === 1)).toBe(true);

    // Active poll ok + partial_failure + failed
    await scheduler.runActivePoll();
    pollFailMode = 'partial';
    await scheduler.runActivePoll();
    pollFailMode = 'all';
    await scheduler.runActivePoll();
    expect(entries.some((e) => e.level === 30 && e.operation === 'active_poll' && e.status === 'ok' && e.preGameSent === 2)).toBe(true);
    expect(entries.some((e) => e.level === 30 && e.operation === 'active_poll' && e.status === 'partial_failure' && e.providersFailed === 1)).toBe(true);
    expect(entries.some((e) => e.level === 30 && e.operation === 'active_poll' && e.status === 'failed' && e.providersSucceeded === 0 && e.providersFailed === 2)).toBe(true);
  });
});
