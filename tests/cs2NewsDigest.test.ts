import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import {
  applyCs2NewsSpoilerShield,
  buildCs2NewsDigestEmbeds,
  runCs2NewsDigest,
  runCs2RosterWatch,
} from '../src/core/cs2NewsDigest.js';
import { HealthWatchdog, type AlertDispatcher } from '../src/core/healthWatchdog.js';
import { createLogger } from '../src/core/logger.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { HealthRepository } from '../src/db/health.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  buildCs2GoogleNewsQuery,
  filterCs2NewsForTeam,
  isConfirmedCs2RosterMove,
  parseCs2RssFeed,
} from '../src/providers/cs2/newsProvider.js';
import { HttpFetchError } from '../src/providers/http.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('CS2 HLTV + Google News RSS Digest, Hourly Roster Watch & Watchdog', () => {
  it('builds disambiguated queries, parses RSS feeds, enforces boundary-safe team matching, filters confirmed moves, and shields spoilers', () => {
    const query = buildCs2GoogleNewsQuery('Natus Vincere');
    expect(query).toContain('"Natus Vincere"');
    expect(query).toContain('CS2');
    expect(query).toContain('Counter-Strike');
    expect(query).toContain('HLTV');

    const rss = `<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>FURIA defeats Natus Vincere 3-1 to win PGL Major Singapore</title>
          <link>https://www.hltv.org/news/99999/furia-beats-navi</link>
          <pubDate>Sun, 20 Dec 2026 02:00:00 GMT</pubDate>
          <guid>hltvnews99999</guid>
        </item>
      </channel></rss>`;
    const hltvItems = parseCs2RssFeed(rss, 'hltv_rss', 5);
    expect(hltvItems).toHaveLength(1);
    expect(hltvItems[0]?.itemKey).toMatch(/^cs2_hltv:/);
    expect(hltvItems[0]?.source).toBe('hltv_rss');

    const gnewsItems = parseCs2RssFeed(rss, 'google_news', 5);
    expect(gnewsItems[0]?.itemKey).toMatch(/^cs2_gnews:/);

    // Boundary & case safety for short ambiguous tokens (e.g., G2, BIG)
    const sampleHeadlines = [
      { itemKey: '1', source: 'hltv_rss' as const, headline: 'G2 unveil new rifleman ahead of IEM', url: null, publishedAt: '2026-12-20T02:00:00Z' },
      { itemKey: '2', source: 'hltv_rss' as const, headline: 'A big win for regional CS2 qualifiers', url: null, publishedAt: '2026-12-20T02:00:00Z' },
      { itemKey: '3', source: 'hltv_rss' as const, headline: 'PG20 tournament expands prize pool', url: null, publishedAt: '2026-12-20T02:00:00Z' },
      { itemKey: '4', source: 'hltv_rss' as const, headline: 'BIG sign experienced IGL for 2027 season', url: null, publishedAt: '2026-12-20T02:00:00Z' },
    ];
    expect(filterCs2NewsForTeam(sampleHeadlines, 'G2').map((i) => i.itemKey)).toEqual(['1']);
    expect(filterCs2NewsForTeam(sampleHeadlines, 'BIG').map((i) => i.itemKey)).toEqual(['4']);

    // Confirmed roster moves vs rumors/questions/reports
    expect(isConfirmedCs2RosterMove('Official: FaZe signs star AWPer for 2027')).toBe(true);
    expect(isConfirmedCs2RosterMove('NAVI bench veteran support player ahead of Spring')).toBe(true);
    expect(isConfirmedCs2RosterMove('Report: Vitality in talks with new rifler')).toBe(false);
    expect(isConfirmedCs2RosterMove('Sources say MOUZ could explore tryouts?')).toBe(false);
    expect(isConfirmedCs2RosterMove('Rumor: G2 reportedly eyeing academy promotion')).toBe(false);
    expect(isConfirmedCs2RosterMove('Future of FaZe Lineup Uncertain After PGL Singapore Major 2026 Exit')).toBe(false);

    // Spoiler shield
    expect(applyCs2NewsSpoilerShield('FURIA defeats NAVI 3-1', false)).toBe('||FURIA defeats NAVI 3-1||');
    expect(applyCs2NewsSpoilerShield('NAVI bootcamp starts in Berlin', false)).toBe('NAVI bootcamp starts in Berlin');
    expect(applyCs2NewsSpoilerShield('NAVI bootcamp starts in Berlin', true)).toBe('||NAVI bootcamp starts in Berlin||');
  });

  it('deduplicates across HLTV and Google News, stays silent when empty, alerts #health after 3 failures, and chunks embeds', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const healthRepo = new HealthRepository(db);
    const newsRepo = new NewsRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
    settingsRepo.setNewsChannel('g1', 'ch-news', 'Justin');
    settingsRepo.setHealthChannel('g1', 'ch-health', 'Justin');
    subRepo.addSubscription({
      guildId: 'g1',
      leagueCode: 'cs2',
      externalTeamId: 'navi',
      canonicalName: 'Natus Vincere',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const healthAlerts: EmbedBuilder[] = [];
    const newsEmbeds: EmbedBuilder[] = [];
    const dispatcher: AlertDispatcher = {
      sendEmbed: vi.fn(async (channelId: string, embed: EmbedBuilder) => {
        if (channelId === 'ch-health') healthAlerts.push(embed);
        else newsEmbeds.push(embed);
        return 'm1';
      }),
      sendOwnerDm: vi.fn(async () => 'dm1'),
    };
    const watchdog = new HealthWatchdog({
      guildId: 'g1',
      healthRepo,
      settingsRepo,
      dispatcher,
      logger: createLogger('silent'),
    });

    const now = new Date('2026-12-21T01:00:00Z');
    // Silent when empty
    const empty = await runCs2RosterWatch({
      guildId: 'g1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => now,
      fetchHltvRss: async () => [],
      fetchGoogleNews: async () => [],
    });
    expect(empty.sent).toBe(false);
    expect(newsEmbeds).toHaveLength(0);

    // Watch sends confirmed HLTV move and suppresses rumor
    const watch = await runCs2RosterWatch({
      guildId: 'g1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => now,
      fetchHltvRss: async () => [
        {
          itemKey: 'cs2_hltv:1',
          source: 'hltv_rss',
          headline: 'Official: Natus Vincere signs new anchor for 2027 season',
          url: 'https://www.hltv.org/news/1/navi-signs-anchor',
          publishedAt: '2026-12-21T00:15:00Z',
        },
        {
          itemKey: 'cs2_hltv:2',
          source: 'hltv_rss',
          headline: 'Rumor: Natus Vincere reportedly considering benching support?',
          url: 'https://www.hltv.org/news/2/navi-rumor',
          publishedAt: '2026-12-21T00:20:00Z',
        },
      ],
      fetchGoogleNews: async () => [],
    });
    expect(watch.sent).toBe(true);
    expect(watch.itemCount).toBe(1);

    // Cross-stream dedup: Google News carrying the same headline is suppressed in the scheduled digest
    const digestDup = await runCs2NewsDigest({
      guildId: 'g1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => new Date('2026-12-21T02:00:00Z'),
      fetchHltvRss: async () => [],
      fetchGoogleNews: async () => [
        {
          itemKey: 'cs2_gnews:99',
          source: 'google_news',
          headline: 'Natus Vincere signs new anchor for 2027 season - HLTV.org',
          url: 'https://news.google.com/rss/articles/CBMiCs2Dup?oc=5',
          publishedAt: '2026-12-21T00:30:00Z',
        },
      ],
    });
    expect(digestDup.sent).toBe(false);

    // 3 consecutive HTTP 503 failures trigger silent #health alerts for cs2-hltv-rss & cs2-google-news-rss
    const failHltv = vi.fn(async () => {
      throw new HttpFetchError('HTTP 503 fetching HLTV', 503, 'https://www.hltv.org/rss/news', 'Unavailable');
    });
    const failGnews = vi.fn(async () => {
      throw new HttpFetchError('HTTP 404 fetching Google News', 404, 'https://news.google.com/rss/search?q=cs2', 'Not Found');
    });
    for (let i = 0; i < 3; i += 1) {
      await runCs2RosterWatch({
        guildId: 'g1',
        subRepo,
        matchRepo,
        settingsRepo,
        newsRepo,
        dispatcher,
        logger: createLogger('silent'),
        watchdog,
        nowProvider: () => new Date(`2026-12-21T0${3 + i}:00:00Z`),
        fetchHltvRss: failHltv,
        fetchGoogleNews: failGnews,
      });
    }
    const alertTitles = healthAlerts.map((e) => e.toJSON().title ?? '');
    expect(alertTitles.some((t) => t.includes('cs2-hltv-rss'))).toBe(true);
    expect(alertTitles.some((t) => t.includes('cs2-google-news-rss'))).toBe(true);

    // Multi-team chunking produces (cont.) fields and paginates embeds
    const longSections = Array.from({ length: 7 }, (_, tIdx) => ({
      teamId: `t${tIdx}`,
      teamName: `CS2 Org ${tIdx + 1}`,
      spoilerShieldActive: false,
      items: Array.from({ length: 5 }, (__, iIdx) => ({
        itemKey: `cs2_hltv:${tIdx}:${iIdx}`,
        source: 'hltv_rss' as const,
        headline: `CS2 Org ${tIdx + 1} extended 2027 Major cycle preview, tactical veto analysis, coaching staff interview, and LAN bootcamp report #${iIdx + 1} ahead of IEM`,
        url: `https://www.hltv.org/news/${tIdx}${iIdx}/cs2-org-extended-preview-slug-for-chunking-verification`,
        publishedAt: '2026-12-20T22:00:00Z',
      })),
    }));
    const chunked = buildCs2NewsDigestEmbeds({ generatedAt: now, sections: longSections });
    expect(chunked.length).toBeGreaterThanOrEqual(2);
    expect(chunked.flatMap((e) => e.toJSON().fields ?? []).some((f) => f.name.endsWith('(cont.)'))).toBe(true);

    db.close();
  });
});
