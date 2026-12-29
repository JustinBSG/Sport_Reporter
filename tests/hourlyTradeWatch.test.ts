import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HealthWatchdog, type AlertDispatcher } from '../src/core/healthWatchdog.js';
import { createLogger } from '../src/core/logger.js';
import { runLolNewsDigest, runLolTradeWatch } from '../src/core/lolNewsDigest.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import {
  buildNbaNewsDigestEmbeds,
  buildNbaTradeWatchEmbeds,
  runNbaTradeWatch,
} from '../src/core/nbaNewsDigest.js';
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
} from '../src/providers/lol/newsProvider.js';
import {
  isConfirmedNbaTradeOrSigningHeadline,
  parseNbaShamsBreakingNews,
} from '../src/providers/nba/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Hourly Confirmed Trade Watch, Shams ESPN Parser, Watchdog 404 & Chunked Digests', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('filters ESPN news strictly to confirmed HeadlineNews trades/signings across all bylines (zero rumors, trackers, or Story columns)', () => {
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

  it('accepts non-Shams HeadlineNews trades/releases and wire copy while rejecting Story/Media/Preview/Recap and non-move verb phrases', () => {
    const parsed = parseNbaShamsBreakingNews({
      articles: [
        {
          id: 50911368,
          byline: 'Anthony Slater',
          type: 'HeadlineNews',
          headline: 'Sources: Warriors land Anthony Davis, ship Draymond Green to Wizards',
          published: '2026-12-29T19:39:00Z',
          links: {
            web: {
              href: 'https://www.espn.com/nba/story/_/id/50911368/sources-anthony-davis-warriors-wiz-get-draymond-green',
            },
          },
        },
        {
          id: 50902680,
          byline: 'Anthony Slater',
          type: 'headlinenews',
          headline: 'Nuggets grant veteran DeMar DeRozan his release',
          published: '2026-12-29T02:45:00Z',
        },
        {
          id: 999001,
          byline: null,
          type: 'HeadlineNews',
          headline: 'Bulls finalize two-way signing with guard',
          published: '2026-12-29T01:00:00Z',
        },
        {
          id: 43671482,
          byline: 'ESPN staff',
          type: 'Story',
          headline: 'Anthony Davis-Draymond Green trade leads list of surprising NBA deals',
          published: '2026-12-29T19:35:24Z',
        },
        {
          id: 50433531,
          byline: 'ESPN',
          type: 'Story',
          headline: 'NBA trade tracker: Every deal of the 2026-27 season',
          published: '2026-12-29T18:38:49Z',
        },
        {
          id: 50860930,
          byline: 'NBA Insiders',
          type: 'Story',
          headline: 'Anthony Davis trade guide: 76ers, Warriors, Hawks, Blazers, Raptors proposals',
          published: '2026-12-28T15:43:59Z',
        },
        {
          id: 508999,
          byline: 'Shams Charania',
          type: 'Story',
          headline: 'Sources: Celtics sign veteran forward to contract',
          published: '2026-12-29T15:00:00Z',
        },
        {
          id: 50911526,
          byline: null,
          type: 'Media',
          headline: 'Shams breaks down massive blockbuster that sends AD to Warriors',
          published: '2026-12-29T18:56:01Z',
        },
        {
          id: 50907430,
          byline: null,
          type: 'Preview',
          headline: 'Lakers sign off on lineup tweak before matchup',
          published: '2026-12-29T07:04:33Z',
        },
        {
          id: 50898271,
          byline: null,
          type: 'Recap',
          headline: 'Warriors trade baskets late to edge Wizards',
          published: '2026-12-28T06:01:21Z',
        },
        {
          id: 508998,
          byline: 'Shams Charania',
          headline: 'Sources: Heat sign guard to standard contract',
          published: '2026-12-29T05:00:00Z',
        },
      ],
    });

    expect(parsed.map((item) => item.itemKey)).toEqual([
      'shams:50911368',
      'shams:50902680',
      'shams:999001',
    ]);
    expect(parsed[0]?.byline).toBe('Anthony Slater');
    expect(parsed[2]?.byline).toBe('ESPN');

    // Positive headline patterns
    for (const headline of [
      'BREAKING: New York Knicks All-Star Karl-Anthony Towns has agreed on a four-year, $220 million contract extension with the franchise through 2030-31, Jessica Holtz of CAA tells ESPN.',
      'Sources: Warriors land Anthony Davis, ship Draymond Green to Wizards',
      'Nuggets grant veteran DeMar DeRozan his release',
      'Sources: Heat deal Jimmy Butler to Warriors in multi-team blockbuster',
      'Sources: Celtics dealt guard to Spurs for future draft capital',
      'Sources: Wizards send Anthony Davis to Warriors in blockbuster',
    ]) {
      expect(isConfirmedNbaTradeOrSigningHeadline(headline), headline).toBe(true);
    }

    // Negative headline patterns (rumors, expansion/award franchises, trackers, injury/game verbs)
    for (const headline of [
      'Sources: NBA to award Vegas, Seattle franchises to Walmart heiress, Kraken owner',
      'NBA trade tracker: Every deal of the 2026-27 season',
      'Anthony Davis trade guide: 76ers, Warriors, Hawks, Blazers, Raptors proposals',
      "Warriors' Stephen Curry lands awkwardly on right knee, leaves game",
      "Lakers' star lands on injury report ahead of Tuesday's game",
      'Celtics star deals with right ankle soreness ahead of road trip',
      'Lakers deal Celtics their first home loss of the season',
      'Draymond Green sent to locker room after flagrant foul ejection',
      'Curry buzzer-beater sends game to overtime against Nuggets',
      'LeBron James sends message to critics after 40-point night',
    ]) {
      expect(isConfirmedNbaTradeOrSigningHeadline(headline), headline).toBe(false);
    }
  });

  it('uses Shams Charania header when all deals are by Shams and Breaking News header for mixed or beat-writer bylines', () => {
    const generatedAt = new Date('2026-12-29T20:00:00Z');
    const shamsOnly = buildNbaTradeWatchEmbeds({
      generatedAt,
      shamsDeals: [
        {
          itemKey: 'shams:1',
          headline: 'Sources: Lakers sign guard to two-way contract',
          byline: 'Shams Charania',
          url: 'https://www.espn.com/nba/story/_/id/1',
          publishedAt: '2026-12-29T19:00:00Z',
        },
      ],
      teamTransactions: [],
    });
    expect(shamsOnly[0]?.toJSON().fields?.[0]?.name).toBe('Shams Charania (ESPN)');

    const mixedBylines = buildNbaTradeWatchEmbeds({
      generatedAt,
      shamsDeals: [
        {
          itemKey: 'shams:50911368',
          headline: 'Sources: Warriors land Anthony Davis, ship Draymond Green to Wizards',
          byline: 'Anthony Slater',
          url: 'https://www.espn.com/nba/story/_/id/50911368',
          publishedAt: '2026-12-29T19:39:00Z',
        },
      ],
      teamTransactions: [],
    });
    expect(mixedBylines[0]?.toJSON().fields?.[0]?.name).toBe('Breaking News (ESPN)');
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

  it('fetches Google News RSS per LoL team, filters rumors, alerts #health after 3 consecutive HTTP 404s, and resets on recovery', async () => {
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

    // 1. Per-team Google News RSS across 2 subscribed LoL teams filters rumors and keeps confirmed moves
    const fetchGoogleOk = vi.fn(async (teamName: string) => {
      if (teamName === 'T1') {
        return [
          {
            itemKey: 'lol_gnews:ok1',
            source: 'google_news' as const,
            headline: '[Official] T1 re-signs Faker to multi-year contract extension',
            url: 'https://example.com/t1-faker',
            publishedAt: '2026-12-17T03:00:00Z',
          },
        ];
      }
      return [
        {
          itemKey: 'lol_gnews:rumor1',
          source: 'google_news' as const,
          headline: 'Rumor: Gen.G reportedly in talks with LCK support?',
          url: 'https://example.com/geng-rumor',
          publishedAt: '2026-12-17T03:10:00Z',
        },
      ];
    });

    const watchRes = await runLolTradeWatch({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => new Date('2026-12-17T04:00:00Z'),
      fetchGoogleNews: fetchGoogleOk,
    });

    expect(fetchGoogleOk).toHaveBeenCalledTimes(2);
    expect(watchRes.sent).toBe(true);
    expect(watchRes.itemCount).toBe(1);

    // 2. Three consecutive HTTP 404 failures trigger a silent #health alert with Not Found / Gone hint
    const fetch404 = vi.fn(async () => {
      throw new HttpFetchError(
        'HTTP 404 fetching https://news.google.com/rss/search?q=lol',
        404,
        'https://news.google.com/rss/search?q=lol',
        'Not Found'
      );
    });

    for (let i = 0; i < 3; i += 1) {
      await runLolTradeWatch({
        guildId: 'guild-1',
        subRepo,
        matchRepo,
        settingsRepo,
        newsRepo,
        dispatcher,
        logger: createLogger('silent'),
        watchdog,
        nowProvider: () => new Date(`2026-12-17T0${5 + i}:00:00Z`),
        fetchGoogleNews: fetch404,
      });
    }

    expect(healthAlerts).toHaveLength(1);
    const alertJson = healthAlerts[0]!.toJSON();
    expect(alertJson.title).toContain('lol-google-news-rss');
    expect(alertJson.fields?.some((f) => f.value.includes('HTTP 404'))).toBe(true);
    expect(alertJson.fields?.some((f) => f.value.includes('Not Found / Gone'))).toBe(true);
    expect(healthRepo.getProviderHealth('lol-google-news-rss')?.consecutiveFailures).toBe(3);

    // 3. Recovery resets consecutiveFailures to 0
    await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => new Date('2026-12-17T08:00:00Z'),
      fetchGoogleNews: async () => [],
    });
    expect(healthRepo.getProviderHealth('lol-google-news-rss')?.consecutiveFailures).toBe(0);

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
