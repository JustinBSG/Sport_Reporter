import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { runLolNewsDigest, runLolTradeWatch } from '../src/core/lolNewsDigest.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { runNbaNewsDigest, runNbaTradeWatch } from '../src/core/nbaNewsDigest.js';
import {
  deduplicateNbaTransactions,
  MAX_NEWS_AGE_DAYS,
  normalizeNewsHeadline,
  normalizeNewsUrl,
  SEEN_NEWS_RETENTION_DAYS,
} from '../src/core/newsDedup.js';
import { AdaptiveScheduler } from '../src/core/scheduler.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import { parseNbaTransactions } from '../src/providers/nba/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('News & Transaction Deduplication', () => {
  it('drops standalone waived transaction when newer compound transaction covers it and skips redundant clauses across runs', async () => {
    const parsed = parseNbaTransactions({
      transactions: [
        {
          date: '2026-11-11T08:00Z',
          description: 'Signed F Carson Cooper to a two-way contract. Waived C Lawson Lovering.',
          team: { id: '13', displayName: 'Los Angeles Lakers', abbreviation: 'LAL' },
        },
        {
          date: '2026-11-10T08:00Z',
          description: 'Waived C Lawson Lovering.',
          team: { id: '13', displayName: 'Los Angeles Lakers', abbreviation: 'LAL' },
        },
        {
          date: '2026-10-28T07:00Z',
          description: 'Waived F AK Okereke. Signed C Lawson Lovering to a two-way contract.',
          team: { id: '13', displayName: 'Los Angeles Lakers', abbreviation: 'LAL' },
        },
      ],
    });

    expect(parsed).toHaveLength(2);
    expect(parsed.some((tx) => tx.description === 'Waived C Lawson Lovering.')).toBe(false);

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

    const now1 = new Date('2026-11-11T12:00:00Z');
    const first = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now1,
      fetchShamsBreaking: async () => [],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:2026-11-11T08:00:00.000Z:compound',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed F Carson Cooper to a two-way contract. Waived C Lawson Lovering.',
          publishedAt: '2026-11-11T08:00:00.000Z',
        },
      ],
    });
    expect(first.sent).toBe(true);
    expect(first.itemCount).toBe(1);

    // Later fetch only surfaces the standalone waived clause on an older or new timestamp -> suppressed
    const now2 = new Date('2026-11-11T13:00:00Z');
    const second = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now2,
      fetchShamsBreaking: async () => [],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:2026-11-10T08:00:00.000Z:standalone',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Waived C Lawson Lovering.',
          publishedAt: '2026-11-10T08:00:00.000Z',
        },
      ],
    });
    expect(second.sent).toBe(false);
    expect(second.itemCount).toBe(0);

    // Verify helper window retains separate clauses outside window
    const distant = deduplicateNbaTransactions([
      {
        teamId: '13',
        description: 'Waived C Lawson Lovering.',
        publishedAt: '2026-12-01T08:00:00Z',
      },
      {
        teamId: '13',
        description: 'Waived C Lawson Lovering.',
        publishedAt: '2026-10-01T08:00:00Z',
      },
    ]);
    expect(distant).toHaveLength(2);

    db.close();
  });

  it('prevents cross-stream ESPN duplicate between Shams hourly watch and scheduled NBA digest even when headline or timestamp edits', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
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

    const now = new Date('2026-12-17T06:00:00Z');
    const tradeRes = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchShamsBreaking: async () => [
        {
          itemKey: 'shams:50805584',
          headline: 'Sources: Nuggets trading Gordon to Clippers for Hachimura, Jones, Dunn',
          byline: 'Shams Charania and Anthony Slater',
          url: 'https://www.espn.com/nba/story/_/id/50805584/sources-nuggets-trading-gordon-clippers-three-players',
          publishedAt: '2026-12-17T04:31:44Z',
        },
      ],
      fetchTransactions: async () => [],
    });
    expect(tradeRes.sent).toBe(true);

    const digestRes = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-17T13:00:00Z'),
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:50805584',
          teamId: '13',
          headline: 'Nuggets trading Gordon to Clippers for Hachimura, Jones, Dunn',
          description: null,
          url: 'http://espn.com/nba/story/_/id/50805584/nuggets-trading-gordon-clippers?utm_source=espn',
          publishedAt: '2026-12-17T05:05:07Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });

    expect(digestRes.sent).toBe(false);
    expect(digestRes.itemCount).toBe(0);
    expect(sent).toHaveLength(1);
    db.close();
  });

  it('deduplicates league-wide ESPN articles across multiple subscribed NBA teams', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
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
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '3',
      canonicalName: 'New Orleans Pelicans',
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

    const res = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-17T13:00:00Z'),
      fetchTeamNews: async (teamId) => [
        {
          itemKey: `news:${teamId}:50790752`,
          teamId,
          headline: "NBA Power Rankings: Every team's most impactful bench player",
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/50790752/power-rankings-week-8-best-bench-players',
          publishedAt: '2026-12-16T16:40:45Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });

    expect(res.sent).toBe(true);
    expect(res.itemCount).toBe(1);
    const fields = sent[0]!.toJSON().fields ?? [];
    expect(fields).toHaveLength(1);
    expect(fields[0]?.name).toContain('Los Angeles Lakers');
    db.close();
  });

  it('deduplicates Google News L2M RSS items when guid and tracking URL rotate for the same headline', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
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

    const dispatcher = {
      sendEmbed: vi.fn(async () => 'm1'),
    };
    const now = new Date('2026-12-17T01:00:00Z');

    const first = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchTeamNews: async () => [],
      fetchRefereeRss: async () => [
        {
          itemKey: 'l2m:first-opaque-hash',
          title: "NBA's Last Two Minute Report Says Jazz's Nurkic Should Have Been Called for Delay - RG.org",
          source: 'RG.org',
          url: 'https://news.google.com/rss/articles/CBMiAAA111?oc=5',
          publishedAt: '2026-12-16T23:00:00Z',
        },
      ],
    });
    expect(first.sent).toBe(true);

    const second = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-17T13:00:00Z'),
      fetchTeamNews: async () => [],
      fetchRefereeRss: async () => [
        {
          itemKey: 'l2m:rotated-second-hash',
          title: "NBA’s Last Two Minute Report Says Jazz’s Nurkic Should Have Been Called for Delay - Yahoo Sports",
          source: 'Yahoo Sports',
          url: 'https://news.google.com/rss/articles/CBMiBBB222?oc=5',
          publishedAt: '2026-12-16T23:05:00Z',
        },
      ],
    });

    expect(second.sent).toBe(false);
    expect(second.itemCount).toBe(0);
    db.close();
  });

  it('deduplicates LoL items across Reddit and Google News and from hourly roster watch to scheduled digest', async () => {
    expect(normalizeNewsUrl('https://www.espn.com/nba/story/_/id/50805584/?utm_source=x&oc=5#top')).toBe(
      'espn.com/nba/story/_/id/50805584'
    );
    expect(normalizeNewsHeadline("[Official] T1 re-signs Faker through 2029 - Dexerto")).toBe(
      't1 re signs faker through 2029'
    );

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    const newsRepo = new NewsRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
    settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const dispatcher = {
      sendEmbed: vi.fn(async () => 'm1'),
    };
    const now = new Date('2026-12-17T06:00:00Z');

    const watch = await runLolTradeWatch({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchSubredditRss: async () => [
        {
          itemKey: 'lol_reddit:1',
          source: 'reddit',
          headline: '[Official] T1 re-signs Faker through 2029',
          url: 'https://www.reddit.com/r/leagueoflegends/comments/xyz',
          publishedAt: '2026-12-17T04:00:00Z',
        },
      ],
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:1',
          source: 'google_news',
          headline: 'Official: T1 re-signs Faker through 2029 - Sheep Esports',
          url: 'https://news.google.com/rss/articles/CBMiLoL?oc=5',
          publishedAt: '2026-12-17T04:05:00Z',
        },
      ],
    });
    expect(watch.sent).toBe(true);
    expect(watch.itemCount).toBe(1);

    // Later scheduled digest with Google News version of same move -> already suppressed
    const digest = await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-17T13:00:00Z'),
      fetchSubredditRss: async () => [],
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:99',
          source: 'google_news',
          headline: 'T1 re-signs Faker through 2029 - Inven Global',
          url: 'https://news.google.com/rss/articles/CBMiLoL2?oc=5',
          publishedAt: '2026-12-17T05:00:00Z',
        },
      ],
    });

    expect(digest.sent).toBe(false);
    expect(digest.itemCount).toBe(0);
    db.close();
  });

  it('skips stale news/transactions older than MAX_NEWS_AGE_DAYS and enforces retention > freshness', async () => {
    expect(SEEN_NEWS_RETENTION_DAYS).toBeGreaterThan(MAX_NEWS_AGE_DAYS);
    expect(SEEN_NEWS_RETENTION_DAYS).toBe(30);
    expect(MAX_NEWS_AGE_DAYS).toBe(7);

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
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
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const dispatcher = { sendEmbed: vi.fn(async () => 'm1') };
    const now = new Date('2026-12-17T13:00:00Z');

    const tradeRes = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchShamsBreaking: async () => [
        {
          itemKey: 'shams:old',
          headline: 'Sources: Old NBA trade completed weeks ago',
          byline: 'Shams Charania',
          url: 'https://www.espn.com/nba/story/_/id/9001',
          publishedAt: '2026-12-01T00:00:00Z',
        },
      ],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:old',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed F Old Player to a two-way contract.',
          publishedAt: '2026-11-11T08:00:00Z',
        },
      ],
    });
    expect(tradeRes.sent).toBe(false);

    const nbaRes = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:old',
          teamId: '13',
          headline: 'Very old Lakers story',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/9002',
          publishedAt: '2026-12-01T00:00:00Z',
        },
      ],
      fetchRefereeRss: async () => [
        {
          itemKey: 'l2m:old',
          title: 'Old L2M report from May',
          source: 'News',
          url: 'https://news.google.com/rss/articles/old-l2m',
          publishedAt: '2026-05-14T07:00:00Z',
        },
      ],
    });
    expect(nbaRes.sent).toBe(false);

    const lolRes = await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchSubredditRss: async () => [],
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:old',
          source: 'google_news',
          headline: 'T1 offseason update from July',
          url: 'https://news.google.com/rss/articles/old-lol',
          publishedAt: '2026-07-14T07:00:00Z',
        },
      ],
    });
    expect(lolRes.sent).toBe(false);
    expect(dispatcher.sendEmbed).not.toHaveBeenCalled();

    db.close();
  });

  it('serializes concurrent scheduler trade watch and news digest runs to avoid overlapping seen_news_items checks', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const logger = createLogger('silent');
    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, { sendEmbed: async () => null }, logger);

    const events: string[] = [];
    let releaseFirst!: () => void;
    const firstGate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });

    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [],
      evaluator,
      onHourlyTradeWatch: async () => {
        events.push('trade:start');
        await firstGate;
        events.push('trade:end');
      },
      onNewsDigest: async () => {
        events.push('digest:start');
        events.push('digest:end');
      },
      logger,
    });

    const p1 = scheduler.runHourlyTradeWatch(new Date('2026-12-17T01:02:00Z'));
    const p2 = scheduler.runNewsDigestIfDue(new Date('2026-12-17T01:02:00Z'));

    // Give microtask queue a moment; digest must NOT start while trade watch is still running
    await Promise.resolve();
    await Promise.resolve();
    expect(events).toEqual(['trade:start']);

    releaseFirst();
    const [r1, r2] = await Promise.all([p1, p2]);
    expect(r1).toBe(true);
    expect(r2).toBe(true);
    expect(events).toEqual(['trade:start', 'trade:end', 'digest:start', 'digest:end']);

    db.close();
  });
});
