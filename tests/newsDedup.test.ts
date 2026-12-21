import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { runEplNewsDigest } from '../src/core/eplNewsDigest.js';
import { createLogger } from '../src/core/logger.js';
import { runLolNewsDigest, runLolTradeWatch } from '../src/core/lolNewsDigest.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { runNbaNewsDigest, runNbaTradeWatch } from '../src/core/nbaNewsDigest.js';
import {
  deduplicateNbaTransactions,
  DIGEST_WINDOW_HOURS,
  HOURLY_WATCH_WINDOW_HOURS,
  isWithinReportWindow,
  MAX_NEWS_AGE_DAYS,
  NBA_TRANSACTION_WINDOW_HOURS,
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
import { filterCs2NewsForTeam } from '../src/providers/cs2/newsProvider.js';
import { parseNbaTransactions, parseRssItems } from '../src/providers/nba/newsProvider.js';
import { decodeHtmlEntities, parseRssOrAtomEntries } from '../src/providers/xml.js';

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
          publishedAt: '2026-12-17T08:40:45Z',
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
          publishedAt: '2026-12-17T02:05:00Z',
        },
      ],
    });

    expect(second.sent).toBe(false);
    expect(second.itemCount).toBe(0);
    db.close();
  });

  it('deduplicates LoL items across outlets and from hourly roster watch to scheduled digest', async () => {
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
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:1',
          source: 'google_news',
          headline: '[Official] T1 re-signs Faker through 2029',
          url: 'https://news.google.com/rss/articles/CBMiLoL0?oc=5',
          publishedAt: '2026-12-17T04:30:00Z',
        },
        {
          itemKey: 'lol_gnews:2',
          source: 'google_news',
          headline: 'Official: T1 re-signs Faker through 2029 - Sheep Esports',
          url: 'https://news.google.com/rss/articles/CBMiLoL?oc=5',
          publishedAt: '2026-12-17T04:35:00Z',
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
    expect(DIGEST_WINDOW_HOURS).toBe(12);
    expect(HOURLY_WATCH_WINDOW_HOURS).toBe(2);
    expect(NBA_TRANSACTION_WINDOW_HOURS).toBe(24);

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

  it('reproduces the 2026-12-21 21:00 HKT deployment digest and drops stale NBA, L2M, and LoL items', async () => {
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

    const sent: EmbedBuilder[] = [];
    const dispatcher = {
      sendEmbed: vi.fn(async (_ch: string, embed: EmbedBuilder) => {
        sent.push(embed);
        return 'm1';
      }),
    };
    const now = new Date('2026-12-21T13:00:00Z'); // 21:00 HKT; window is (01:00Z, 13:00Z]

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
          itemKey: 'news:13:fresh-1',
          teamId: '13',
          headline: 'Los Angeles plays Indiana, seeks 5th straight win',
          description: null,
          url: 'https://www.espn.com/nba/preview?gameId=401910167',
          publishedAt: '2026-12-21T07:03:45Z',
        },
        {
          itemKey: 'news:13:fresh-2',
          teamId: '13',
          headline: 'Which NBA father-son duos have the most points?',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/41571864',
          publishedAt: '2026-12-21T03:40:45Z',
        },
        {
          itemKey: 'news:13:stale-14h',
          teamId: '13',
          headline: "Anthony Edwards uses his dog's Instagram to troll Luka Doncic",
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/50841199',
          publishedAt: '2026-12-20T23:00:53Z',
        },
        {
          itemKey: 'news:13:stale-18h',
          teamId: '13',
          headline: "Short-handed Lakers, 'a very connected group,' close road trip by topping Nuggets",
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/50835675',
          publishedAt: '2026-12-20T19:06:32Z',
        },
        {
          itemKey: 'news:13:stale-31h',
          teamId: '13',
          headline: 'Los Angeles Lakers vs. Denver Nuggets: Game Highlights',
          description: null,
          url: 'https://www.espn.com/video/clip/_/id/50835099',
          publishedAt: '2026-12-20T05:22:31Z',
        },
      ],
      fetchRefereeRss: async () => [
        {
          itemKey: 'l2m:stale-3d',
          title: 'L2M report from 3.6 days ago',
          source: 'Bring Me the Sports',
          url: 'https://news.google.com/rss/articles/stale-l2m-1',
          publishedAt: '2026-12-17T22:58:51Z',
        },
        {
          itemKey: 'l2m:stale-36h',
          title: 'NBA admits to blowing call late in Warriors loss to Raptors',
          source: 'The Vacaville Reporter',
          url: 'https://news.google.com/rss/articles/stale-l2m-2',
          publishedAt: '2026-12-20T00:37:36Z',
        },
      ],
    });

    expect(nbaRes.sent).toBe(true);
    expect(nbaRes.itemCount).toBe(2);
    const nbaFields = sent[0]!.toJSON().fields ?? [];
    expect(nbaFields).toHaveLength(1);
    expect(nbaFields[0]?.value).toContain('Los Angeles plays Indiana');
    expect(nbaFields[0]?.value).toContain('father-son duos');
    expect(nbaFields[0]?.value).not.toContain('Anthony Edwards');
    expect(nbaFields.some((f) => f.name.includes('Last Two Minute'))).toBe(false);

    const lolRes = await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:stale-14h',
          source: 'google_news',
          headline: "LCK 2027 Rosters: Every Team's Lineup",
          url: 'https://news.google.com/rss/articles/stale-lol-1',
          publishedAt: '2026-12-20T22:48:46Z',
        },
        {
          itemKey: 'lol_gnews:stale-31h',
          source: 'google_news',
          headline: 'LCK 2026 Road to MSI - Esports Charts',
          url: 'https://news.google.com/rss/articles/stale-lol-2',
          publishedAt: '2026-12-20T05:27:41Z',
        },
      ],
    });

    expect(lolRes.sent).toBe(false);
    expect(lolRes.itemCount).toBe(0);
    expect(sent).toHaveLength(1);
    db.close();
  });

  it('enforces strict (lastReportedAt, now] window, boundary/future rejection, jitter tolerance, quiet runs, cap, and restart persistence', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    const newsRepo1 = new NewsRepository(db);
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

    const dispatcher = { sendEmbed: vi.fn(async () => 'm1') };

    // Run 1 at 07:00Z sends report -> persists lastReportedAt = 07:00Z
    const r1 = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo: newsRepo1,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-21T07:00:00Z'),
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:r1',
          teamId: '13',
          headline: 'Morning Lakers report item',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1001',
          publishedAt: '2026-12-21T06:00:00Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });
    expect(r1.sent).toBe(true);

    // Re-instantiate NewsRepository to simulate bot restart
    const newsRepo2 = new NewsRepository(db);
    expect(newsRepo2.getReportState('guild-1', 'nba:digest')?.lastReportedAt).toBe(
      '2026-12-21T07:00:00.000Z'
    );

    // Run 2 at 13:00Z: rejects 05:00Z (before lastReportedAt even though < 12h),
    // rejects exact 07:00:00Z boundary, rejects future 13:05:00Z, rejects invalid/epoch-0, accepts 09:00:00Z
    const r2 = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo: newsRepo2,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-21T13:00:00Z'),
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:before-watermark',
          teamId: '13',
          headline: 'Late-indexed item before last report',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1002',
          publishedAt: '2026-12-21T05:00:00Z',
        },
        {
          itemKey: 'news:13:exact-boundary',
          teamId: '13',
          headline: 'Exact watermark boundary item',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1003',
          publishedAt: '2026-12-21T07:00:00Z',
        },
        {
          itemKey: 'news:13:future',
          teamId: '13',
          headline: 'Future timestamped item',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1004',
          publishedAt: '2026-12-21T13:05:00Z',
        },
        {
          itemKey: 'news:13:epoch',
          teamId: '13',
          headline: 'Epoch zero invalid date item',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1005',
          publishedAt: new Date(0).toISOString(),
        },
        {
          itemKey: 'news:13:invalid-date',
          teamId: '13',
          headline: 'Malformed date item',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1006',
          publishedAt: 'not-a-date',
        },
        {
          itemKey: 'news:13:valid-r2',
          teamId: '13',
          headline: 'Valid in-window afternoon update',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1007',
          publishedAt: '2026-12-21T09:00:00Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });
    expect(r2.sent).toBe(true);
    expect(r2.itemCount).toBe(1);
    expect(newsRepo2.hasSeen('news:13:valid-r2')).toBe(true);
    expect(newsRepo2.hasSeen('news:13:before-watermark')).toBe(false);
    expect(newsRepo2.hasSeen('news:13:exact-boundary')).toBe(false);
    expect(newsRepo2.hasSeen('news:13:future')).toBe(false);
    expect(newsRepo2.getReportState('guild-1', 'nba:digest')?.lastReportedAt).toBe(
      '2026-12-21T13:00:00.000Z'
    );

    // Quiet run preserves lastReportedAt while advancing lastCheckedAt
    const r3 = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo: newsRepo2,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-21T14:00:00Z'),
      fetchTeamNews: async () => [],
      fetchRefereeRss: async () => [],
    });
    expect(r3.sent).toBe(false);
    expect(newsRepo2.getReportState('guild-1', 'nba:digest')).toEqual({
      guildId: 'guild-1',
      streamKey: 'nba:digest',
      lastCheckedAt: '2026-12-21T14:00:00.000Z',
      lastReportedAt: '2026-12-21T13:00:00.000Z',
    });

    // Jitter tolerance: 09:00:10 HKT (01:00:10Z) -> 21:04:00 HKT (13:04:00Z) keeps 09:02:00 HKT (01:02:00Z)
    newsRepo2.recordReportRun('guild-1', 'nba:digest', new Date('2026-12-22T01:00:10Z'), true);
    const r4 = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo: newsRepo2,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-22T13:04:00Z'),
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:jitter-item',
          teamId: '13',
          headline: 'Item published during jitter gap',
          description: null,
          url: 'https://www.espn.com/nba/story/_/id/1008',
          publishedAt: '2026-12-22T01:02:00Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });
    expect(r4.sent).toBe(true);
    expect(r4.itemCount).toBe(1);

    // Multi-day cap: 3-day-old lastReportedAt caps back to 12h, rejecting 2-day-old item
    newsRepo2.recordReportRun('guild-1', 'lol:digest', new Date('2026-12-20T00:00:00Z'), true);
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });
    const r5 = await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo: newsRepo2,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-23T13:00:00Z'),
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:2d-old',
          source: 'google_news',
          headline: 'T1 article from two days ago',
          url: 'https://news.google.com/rss/articles/2d-old',
          publishedAt: '2026-12-21T13:00:00Z',
        },
      ],
    });
    expect(r5.sent).toBe(false);
    expect(r5.itemCount).toBe(0);

    // Direct helper check for epoch/missing/boundary timestamps
    const win = { startMs: Date.parse('2026-12-21T01:00:00Z'), endMs: Date.parse('2026-12-21T13:00:00Z') };
    expect(isWithinReportWindow('2026-12-21T01:00:00Z', win)).toBe(false);
    expect(isWithinReportWindow('2026-12-21T01:00:01Z', win)).toBe(true);
    expect(isWithinReportWindow('2026-12-21T13:00:00Z', win)).toBe(true);
    expect(isWithinReportWindow('2026-12-21T13:00:01Z', win)).toBe(false);

    db.close();
  });

  it('sorts unordered RSS feeds newest-first before applying limit and handles EPL stale-ESPN fallback', async () => {
    const unorderedXml = `<?xml version="1.0"?>
      <rss><channel>
        <item><title>Old 1</title><link>https://example.com/1</link><pubDate>Mon, 09 Nov 2026 08:00:00 GMT</pubDate><guid>1</guid></item>
        <item><title>Old 2</title><link>https://example.com/2</link><pubDate>Tue, 10 Nov 2026 08:00:00 GMT</pubDate><guid>2</guid></item>
        <item><title>Old 3</title><link>https://example.com/3</link><pubDate>Wed, 11 Nov 2026 08:00:00 GMT</pubDate><guid>3</guid></item>
        <item><title>Old 4</title><link>https://example.com/4</link><pubDate>Thu, 12 Nov 2026 08:00:00 GMT</pubDate><guid>4</guid></item>
        <item><title>Old 5</title><link>https://example.com/5</link><pubDate>Fri, 13 Nov 2026 08:00:00 GMT</pubDate><guid>5</guid></item>
        <item><title>No Date</title><link>https://example.com/nd</link><guid>nd</guid></item>
        <item><title>Newest Buried</title><link>https://example.com/new</link><pubDate>Mon, 21 Dec 2026 11:00:00 GMT</pubDate><guid>new</guid></item>
        <item><title>Second Newest</title><link>https://example.com/new2</link><pubDate>Mon, 21 Dec 2026 10:00:00 GMT</pubDate><guid>new2</guid></item>
      </channel></rss>`;

    const entries = parseRssOrAtomEntries(unorderedXml, 2);
    expect(entries.map((e) => e.title)).toEqual(['Newest Buried', 'Second Newest']);

    const l2mItems = parseRssItems(unorderedXml);
    expect(l2mItems[0]?.title).toBe('Newest Buried');
    expect(l2mItems[1]?.title).toBe('Second Newest');
    expect(l2mItems.at(-1)?.title).toBe('No Date');

    // EPL digest must still fetch Google News when all 5+ ESPN articles are outside the 12h window
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    const newsRepo = new NewsRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
    settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'epl',
      externalTeamId: '359',
      canonicalName: 'Arsenal',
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
    const fetchGoogleNews = vi.fn(async () => [
      {
        itemKey: 'epl_gnews:fresh-1',
        source: 'google_news' as const,
        headline: 'Fresh Arsenal tactical update',
        url: 'https://news.google.com/rss/articles/ars-fresh',
        publishedAt: '2026-12-21T11:30:00Z',
      },
    ]);

    const eplRes = await runEplNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-21T13:00:00Z'),
      fetchTeamNews: async () =>
        Array.from({ length: 6 }, (_, i) => ({
          itemKey: `epl_news:359:stale-${i}`,
          source: 'espn' as const,
          headline: `Stale Arsenal article ${i}`,
          url: `https://www.espn.com/soccer/story/_/id/200${i}`,
          publishedAt: '2026-12-20T20:00:00Z',
        })),
      fetchGoogleNews,
    });

    expect(fetchGoogleNews).toHaveBeenCalledTimes(1);
    expect(eplRes.sent).toBe(true);
    expect(eplRes.itemCount).toBe(1);
    expect(sent[0]?.toJSON().fields?.[0]?.value).toContain('Fresh Arsenal tactical update');
    db.close();
  });

  it('uses 2h/lastReportedAt window for Shams breaking news and 24h window for day-rounded ESPN NBA transactions', async () => {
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

    const res = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-21T13:00:00Z'),
      fetchShamsBreaking: async () => [
        {
          itemKey: 'shams:stale-3h',
          headline: 'Sources: Lakers waive guard in old update',
          byline: 'Shams Charania',
          url: 'https://www.espn.com/nba/story/_/id/3001',
          publishedAt: '2026-12-21T10:00:00Z',
        },
        {
          itemKey: 'shams:fresh-1h',
          headline: 'Sources: Lakers sign forward to two-way contract',
          byline: 'Shams Charania',
          url: 'https://www.espn.com/nba/story/_/id/3002',
          publishedAt: '2026-12-21T12:00:00Z',
        },
      ],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:day-rounded-today',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed F Fresh TwoWay to a two-way contract.',
          publishedAt: '2026-12-21T08:00:00.000Z', // 5h ago (midnight Pacific stamp) -> accepted
        },
        {
          itemKey: 'tx:13:stale-29h',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Waived G Old Cut.',
          publishedAt: '2026-12-20T08:00:00.000Z', // 29h ago -> rejected
        },
      ],
    });

    expect(res.sent).toBe(true);
    expect(res.itemCount).toBe(2);
    const fields = sent[0]!.toJSON().fields ?? [];
    const shamsField = fields.find((f) => f.name.includes('Shams'));
    const txField = fields.find((f) => f.name.includes('Official Transactions'));
    expect(shamsField?.value).toContain('two-way contract');
    expect(shamsField?.value).not.toContain('old update');
    expect(txField?.value).toContain('Fresh TwoWay');
    expect(txField?.value).not.toContain('Old Cut');
    db.close();
  });

  it('decodes HTML entities with fast-path and preserves cached CS2 team alias boundaries', () => {
    expect(decodeHtmlEntities('  Clean   headline  text  ')).toBe('Clean headline text');
    expect(
      decodeHtmlEntities('FURIA &amp; NAVI&#39;s &quot;Major&quot;&nbsp;&lt;Final&gt; &apos;26&apos;')
    ).toBe('FURIA & NAVI\'s "Major" <Final> \'26\'');

    const items = [
      { itemKey: '1', source: 'hltv_rss' as const, headline: 'G2 advance to semifinals', url: null, publishedAt: '2026-12-21T10:00:00Z' },
      { itemKey: '2', source: 'hltv_rss' as const, headline: 'A big win in pg20 regional play', url: null, publishedAt: '2026-12-21T10:00:00Z' },
      { itemKey: '3', source: 'hltv_rss' as const, headline: 'CustomTagOrg sign rifler', url: null, publishedAt: '2026-12-21T10:00:00Z' },
    ];
    // Repeated calls hit teamPatternCache while preserving exact case & boundary safety
    expect(filterCs2NewsForTeam(items, 'G2').map((i) => i.itemKey)).toEqual(['1']);
    expect(filterCs2NewsForTeam(items, 'G2').map((i) => i.itemKey)).toEqual(['1']);
    // extraAliases bypasses default cache cleanly without poisoning default lookup
    expect(filterCs2NewsForTeam(items, 'G2', ['CustomTagOrg']).map((i) => i.itemKey)).toEqual(['1', '3']);
    expect(filterCs2NewsForTeam(items, 'G2').map((i) => i.itemKey)).toEqual(['1']);
  });
});
