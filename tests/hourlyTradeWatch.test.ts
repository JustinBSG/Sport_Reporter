import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HealthWatchdog, type AlertDispatcher } from '../src/core/healthWatchdog.js';
import { createLogger } from '../src/core/logger.js';
import { runLolNewsDigest, runLolTradeWatch } from '../src/core/lolNewsDigest.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { buildNbaNewsDigestEmbeds, runNbaTradeWatch } from '../src/core/nbaNewsDigest.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { HealthRepository } from '../src/db/health.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import { HttpFetchError } from '../src/providers/http.js';
import {
  isConfirmedLolRosterMove,
  isRedditOnCooldown,
  resetRedditCooldownForTests,
} from '../src/providers/lol/newsProvider.js';
import {
  isConfirmedNbaTradeOrSigningHeadline,
  parseNbaShamsBreakingNews,
} from '../src/providers/nba/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Hourly Confirmed Trade Watch, Shams ESPN Parser, Reddit 429 & Chunked Digests', () => {
  afterEach(() => {
    resetRedditCooldownForTests();
    vi.useRealTimers();
  });

  it('filters ESPN news strictly to confirmed Shams Charania trades/signings (zero rumors or grades)', () => {
    const parsed = parseNbaShamsBreakingNews({
      articles: [
        {
          id: 1,
          byline: 'Shams Charania and Anthony Slater',
          type: 'HeadlineNews',
          headline: 'Sources: Nuggets trading Gordon to Clippers for Hachimura, Jones, Dunn',
          published: '2026-12-17T04:31:44Z',
          links: { web: { href: 'https://www.espn.com/nba/story/_/id/1' } },
        },
        {
          id: 2,
          byline: 'Shams Charania',
          type: 'HeadlineNews',
          headline: 'Sources: NBA to award Vegas, Seattle franchises to Walmart heiress, Kraken owner',
          published: '2026-12-17T01:37:41Z',
        },
        {
          id: 3,
          byline: 'Zach Kram',
          type: 'Story',
          headline: '2026-27 NBA trade grades: Aaron Gordon, Michael Porter Jr. and more deals',
          published: '2026-12-17T04:29:43Z',
        },
        {
          id: 4,
          byline: 'Shams Charania',
          type: 'HeadlineNews',
          headline: 'Rumor: Lakers linked to potential trade target before deadline?',
          published: '2026-12-17T05:00:00Z',
        },
      ],
    });

    expect(parsed).toHaveLength(1);
    expect(parsed[0]?.itemKey).toBe('shams:1');
    expect(isConfirmedNbaTradeOrSigningHeadline('Sources: Lakers sign guard to two-way contract')).toBe(
      true
    );
    expect(isConfirmedNbaTradeOrSigningHeadline('Knicks could explore trading picks for star')).toBe(
      false
    );
    expect(isConfirmedLolRosterMove('[Official] T1 re-signs Faker through 2029')).toBe(true);
    expect(isConfirmedLolRosterMove('Rumor: BLG in talks with LCK jungler?')).toBe(false);
  });

  it('dispatches hourly NBA Shams & official transactions only when unseen items exist', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const newsRepo = new NewsRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '13',
      canonicalName: 'Los Angeles Lakers',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const sent: EmbedBuilder[] = [];
    const dispatcher = {
      sendEmbed: vi.fn(async (_ch: string, embed: EmbedBuilder) => {
        sent.push(embed);
        return 'm1';
      }),
    };

    const fixedNow = new Date('2026-12-17T06:00:00Z');
    const first = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => fixedNow,
      fetchShamsBreaking: async () => [
        {
          itemKey: 'shams:100',
          headline: 'Sources: Nuggets trading Gordon to Clippers for Hachimura, Jones, Dunn',
          byline: 'Shams Charania',
          url: 'https://www.espn.com/nba/story/_/id/100',
          publishedAt: '2026-12-17T04:31:44Z',
        },
      ],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:1',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed F Carson Cooper to a two-way contract.',
          publishedAt: '2026-12-17T04:00:00Z',
        },
      ],
    });

    expect(first.sent).toBe(true);
    expect(first.itemCount).toBe(2);
    expect(sent[0]?.toJSON().title).toContain('Confirmed Trades & Signings');

    // Next hour with no new stories -> posts ZERO Discord messages
    const second = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-17T07:00:00Z'),
      fetchShamsBreaking: async () => [
        {
          itemKey: 'shams:100',
          headline: 'Sources: Nuggets trading Gordon to Clippers for Hachimura, Jones, Dunn',
          byline: 'Shams Charania',
          url: 'https://www.espn.com/nba/story/_/id/100',
          publishedAt: '2026-12-17T04:31:44Z',
        },
      ],
      fetchTransactions: async () => [],
    });

    expect(second.sent).toBe(false);
    expect(dispatcher.sendEmbed).toHaveBeenCalledTimes(1);
    db.close();
  });

  it('uses single-call Reddit RSS for LoL, alerts #health on HTTP 429, activates 2h cooldown, and falls back cleanly', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    const healthRepo = new HealthRepository(db);
    const newsRepo = new NewsRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
    settingsRepo.setHealthChannel('guild-1', 'ch-health', 'Justin');
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 'geng',
      canonicalName: 'Gen.G',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const healthAlerts: EmbedBuilder[] = [];
    const newsMsgs: EmbedBuilder[] = [];
    const dispatcher: AlertDispatcher = {
      sendEmbed: vi.fn(async (channelId: string, embed: EmbedBuilder) => {
        if (channelId === 'ch-health') healthAlerts.push(embed);
        else newsMsgs.push(embed);
        return 'msg-1';
      }),
      sendOwnerDm: vi.fn(async () => 'dm-1'),
    };
    const watchdog = new HealthWatchdog({
      guildId: 'guild-1',
      healthRepo,
      settingsRepo,
      dispatcher,
      logger: createLogger('silent'),
    });

    // 1. Single-call Reddit across 2 subscribed LoL teams filters rumors and keeps confirmed moves
    const fetchSubredditRss = vi.fn(async () => [
      {
        itemKey: 'lol_reddit:ok1',
        source: 'reddit' as const,
        headline: '[Official] T1 re-signs Faker to multi-year contract extension',
        url: 'https://www.reddit.com/r/leagueoflegends/comments/ok1',
        publishedAt: '2026-12-17T03:00:00Z',
      },
      {
        itemKey: 'lol_reddit:rumor1',
        source: 'reddit' as const,
        headline: 'Rumor: Gen.G reportedly in talks with LCK support?',
        url: 'https://www.reddit.com/r/leagueoflegends/comments/rumor1',
        publishedAt: '2026-12-17T03:10:00Z',
      },
    ]);

    const t1 = new Date('2026-12-17T04:00:00Z');
    const watchRes = await runLolTradeWatch({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => t1,
      fetchSubredditRss,
      fetchGoogleNews: async () => [],
    });

    expect(fetchSubredditRss).toHaveBeenCalledTimes(1); // 1 call total for both teams!
    expect(watchRes.sent).toBe(true);
    expect(watchRes.itemCount).toBe(1);

    // 2. Reddit HTTP 429 alerts #health immediately + activates 2h cooldown while Google News keeps working
    const fetch429 = vi.fn(async () => {
      throw new HttpFetchError('Reddit rate limited', 429, 'Too Many Requests');
    });
    const fetchGoogle = vi.fn(async () => [
      {
        itemKey: 'lol_gnews:fallback1',
        source: 'google_news' as const,
        headline: 'Official: Gen.G welcomes new top laner',
        url: 'https://example.com/geng',
        publishedAt: '2026-12-17T05:00:00Z',
      },
    ]);

    const t2 = new Date('2026-12-17T05:00:00Z');
    const fallbackRes = await runLolTradeWatch({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => t2,
      fetchSubredditRss: fetch429,
      fetchGoogleNews: fetchGoogle,
    });

    expect(healthAlerts).toHaveLength(1);
    expect(healthAlerts[0]?.toJSON().title).toContain('lol-reddit-rss');
    expect(isRedditOnCooldown(new Date('2026-12-17T06:00:00Z'))).toBe(true);
    expect(fallbackRes.sent).toBe(true);

    // During cooldown, Reddit fetcher is not even called
    const skippedFetch = vi.fn(async () => []);
    await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => new Date('2026-12-17T06:00:00Z'),
      fetchSubredditRss: skippedFetch,
      fetchGoogleNews: async () => [],
    });
    expect(skippedFetch).not.toHaveBeenCalled();

    db.close();
  });

  it('auto-splits long general team sections across continuation fields & embeds while keeping L2M unsplit with zero ellipsis', () => {
    const makeArticles = (teamId: string) =>
      Array.from({ length: 5 }, (_, i) => ({
        itemKey: `news:${teamId}:${i}`,
        teamId,
        headline: `Team ${teamId} lengthy feature breakdown story number ${i + 1} with extended tactical analysis and lineup context for upcoming games`,
        description: null,
        url: `https://www.espn.com/nba/story/_/id/5000${teamId}${i}/very-long-descriptive-espn-slug-for-chunking-verification-test`,
        publishedAt: '2026-12-17T02:00:00Z',
      }));

    const sections = Array.from({ length: 8 }, (_, idx) => ({
      teamId: String(idx + 1),
      teamName: `NBA Franchise Number ${idx + 1}`,
      spoilerShieldActive: false,
      transactions: [],
      news: makeArticles(String(idx + 1)),
    }));

    const longL2m = Array.from({ length: 3 }, (_, idx) => ({
      itemKey: `l2m:${idx}`,
      title: `NBA Last Two Minute Report item ${idx + 1} covering final possessions`,
      source: 'News',
      url: `https://news.google.com/rss/articles/${'CBMi'.repeat(85)}_${idx}`,
      publishedAt: '2026-12-17T02:00:00Z',
    }));

    const embeds = buildNbaNewsDigestEmbeds({
      generatedAt: new Date('2026-12-17T01:00:00Z'),
      sections,
      refereeReports: longL2m.map((item) => ({ item, spoilerShieldActive: false })),
    });

    expect(embeds.length).toBeGreaterThanOrEqual(2);
    const allFields = embeds.flatMap((e) => e.toJSON().fields ?? []);
    expect(allFields.some((f) => f.name.endsWith('(cont.)'))).toBe(true);

    const l2mField = allFields.find((f) => f.name.includes('Last Two Minute'));
    expect(l2mField).toBeDefined();
    expect(allFields.filter((f) => f.name.includes('Last Two Minute'))).toHaveLength(1);
    expect(l2mField!.value).not.toContain('…');
    expect(l2mField!.value.length).toBeLessThanOrEqual(1024);
  });

  it('invokes hourly confirmed trade watch on the 1-hour scheduler interval', async () => {
    vi.useFakeTimers();
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const logger = createLogger('silent');
    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, { sendEmbed: async () => null }, logger);

    const onHourlyTradeWatch = vi.fn(async () => undefined);
    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [],
      evaluator,
      onHourlyTradeWatch,
      hourlyTradeCheckIntervalMs: 60 * 60 * 1000,
      logger,
    });

    scheduler.start();
    await vi.advanceTimersByTimeAsync(100);
    expect(onHourlyTradeWatch).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(60 * 60 * 1000);
    expect(onHourlyTradeWatch).toHaveBeenCalledTimes(2);

    scheduler.stop();
    db.close();
  });
});
