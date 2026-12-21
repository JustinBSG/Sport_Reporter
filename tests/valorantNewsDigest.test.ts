import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { HealthWatchdog, type AlertDispatcher } from '../src/core/healthWatchdog.js';
import { createLogger } from '../src/core/logger.js';
import {
  applyValorantNewsSpoilerShield,
  buildValorantNewsDigestEmbeds,
  runValorantNewsDigest,
  runValorantRosterWatch,
} from '../src/core/valorantNewsDigest.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { HealthRepository } from '../src/db/health.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import { HttpFetchError } from '../src/providers/http.js';
import {
  buildValorantGoogleNewsQuery,
  isConfirmedValorantRosterMove,
  parseValorantRssFeed,
} from '../src/providers/valorant/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Valorant Google News RSS Digest, Hourly Roster Watch & Watchdog', () => {
  it('builds disambiguated queries, parses RSS XML, filters confirmed moves, and shields spoilers', () => {
    const query = buildValorantGoogleNewsQuery('Paper Rex');
    expect(query).toContain('"Paper Rex"');
    expect(query).toContain('VALORANT');
    expect(query).toContain('VCT');

    const rss = `<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>Paper Rex beats Leviatan 2-1 at Masters</title>
          <link>https://example.com/prx-lev</link>
          <pubDate>Sun, 20 Dec 2026 02:00:00 GMT</pubDate>
          <guid>val-1</guid>
        </item>
      </channel></rss>`;
    const items = parseValorantRssFeed(rss, 5);
    expect(items).toHaveLength(1);
    expect(items[0]?.itemKey).toMatch(/^val_gnews:/);
    expect(items[0]?.source).toBe('google_news');

    expect(isConfirmedValorantRosterMove('Official: Sentinels signs new controller for VCT 2027')).toBe(true);
    expect(isConfirmedValorantRosterMove('Rumor: FNATIC exploring tryouts with EMEA duelist?')).toBe(false);

    expect(applyValorantNewsSpoilerShield('PRX beats LEV 2-1', false)).toBe('||PRX beats LEV 2-1||');
    expect(applyValorantNewsSpoilerShield('PRX bootcamps in Tokyo', false)).toBe('PRX bootcamps in Tokyo');
    expect(applyValorantNewsSpoilerShield('PRX bootcamps in Tokyo', true)).toBe('||PRX bootcamps in Tokyo||');
  });

  it('deduplicates across watch -> digest, stays silent when empty, alerts #health after 3x 404, and chunks embeds', async () => {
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
      leagueCode: 'valorant',
      externalTeamId: 'prx',
      canonicalName: 'Paper Rex',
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
    const empty = await runValorantRosterWatch({
      guildId: 'g1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => now,
      fetchGoogleNews: async () => [],
    });
    expect(empty.sent).toBe(false);
    expect(newsEmbeds).toHaveLength(0);

    // Watch sends confirmed move and suppresses rumor
    const watch = await runValorantRosterWatch({
      guildId: 'g1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => now,
      fetchGoogleNews: async () => [
        {
          itemKey: 'val_gnews:1',
          source: 'google_news',
          headline: 'Official: Paper Rex signs star duelist for VCT Pacific 2027',
          url: 'https://example.com/prx-sign',
          publishedAt: '2026-12-20T20:00:00Z',
        },
        {
          itemKey: 'val_gnews:2',
          source: 'google_news',
          headline: 'Rumor: Paper Rex considering roster swap?',
          url: 'https://example.com/prx-rumor',
          publishedAt: '2026-12-20T20:05:00Z',
        },
      ],
    });
    expect(watch.sent).toBe(true);
    expect(watch.itemCount).toBe(1);

    // Scheduled digest suppresses the same headline from another URL (cross-stream dedup)
    const digestDup = await runValorantNewsDigest({
      guildId: 'g1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => new Date('2026-12-21T02:00:00Z'),
      fetchGoogleNews: async () => [
        {
          itemKey: 'val_gnews:99',
          source: 'google_news',
          headline: 'Paper Rex signs star duelist for VCT Pacific 2027 - VLR.gg',
          url: 'https://news.google.com/rss/articles/CBMiVal2?oc=5',
          publishedAt: '2026-12-20T21:00:00Z',
        },
      ],
    });
    expect(digestDup.sent).toBe(false);

    // 3 consecutive HTTP 404 failures trigger #health alert for valorant-google-news-rss
    const fail404 = vi.fn(async () => {
      throw new HttpFetchError(
        'HTTP 404 fetching https://news.google.com/rss/search?q=val',
        404,
        'https://news.google.com/rss/search?q=val',
        'Not Found'
      );
    });
    for (let i = 0; i < 3; i += 1) {
      await runValorantRosterWatch({
        guildId: 'g1',
        subRepo,
        matchRepo,
        settingsRepo,
        newsRepo,
        dispatcher,
        logger: createLogger('silent'),
        watchdog,
        nowProvider: () => new Date(`2026-12-21T0${3 + i}:00:00Z`),
        fetchGoogleNews: fail404,
      });
    }
    expect(healthAlerts).toHaveLength(1);
    expect(healthAlerts[0]?.toJSON().title).toContain('valorant-google-news-rss');

    // Multi-team chunking produces (cont.) fields and paginates embeds
    const longSections = Array.from({ length: 7 }, (_, tIdx) => ({
      teamId: `t${tIdx}`,
      teamName: `Valorant Org ${tIdx + 1}`,
      spoilerShieldActive: false,
      items: Array.from({ length: 5 }, (__, iIdx) => ({
        itemKey: `val_gnews:${tIdx}:${iIdx}`,
        source: 'google_news' as const,
        headline: `Valorant Org ${tIdx + 1} extended VCT 2027 roster preview, detailed tactical breakdown, coaching staff interview, and international bootcamp report #${iIdx + 1} ahead of Kickoff`,
        url: `https://news.google.com/rss/articles/CBMiValChunk${tIdx}_${iIdx}_extended_slug_placeholder_for_field_chunking_verification?oc=5`,
        publishedAt: '2026-12-20T22:00:00Z',
      })),
    }));
    const chunked = buildValorantNewsDigestEmbeds({ generatedAt: now, sections: longSections });
    expect(chunked.length).toBeGreaterThanOrEqual(2);
    expect(chunked.flatMap((e) => e.toJSON().fields ?? []).some((f) => f.name.endsWith('(cont.)'))).toBe(true);

    db.close();
  });
});
