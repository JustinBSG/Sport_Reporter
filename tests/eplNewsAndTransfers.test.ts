import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import {
  buildEplNewsDigestEmbeds,
  runEplNewsDigest,
  runEplTransferWatch,
} from '../src/core/eplNewsDigest.js';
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
  isConfirmedEplTransferHeadline,
  parseEplConfirmedTransfers,
} from '../src/providers/epl/newsProvider.js';
import { HttpFetchError } from '../src/providers/http.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('EPL News Digest & Hourly Confirmed Transfer Watch', () => {
  it('filters confirmed transfers/signings strictly (zero rumors) and stays silent when 0 unseen items exist', async () => {
    const parsed = parseEplConfirmedTransfers({
      articles: [
        {
          id: 901,
          type: 'HeadlineNews',
          headline: 'Declan Rice signs new five-year Arsenal contract extension',
          published: '2026-12-17T22:30:00Z',
          links: { web: { href: 'https://www.espn.com/soccer/story/_/id/901' } },
        },
        {
          id: 902,
          type: 'Story',
          headline: 'Transfer talk: Could Arsenal sign a new striker in January?',
          published: '2026-12-17T23:00:00Z',
        },
      ],
    });
    expect(parsed).toHaveLength(1);
    expect(parsed[0]?.itemKey).toBe('epl_transfer:901');
    expect(isConfirmedEplTransferHeadline('Liverpool complete signing of defender on loan deal')).toBe(true);
    expect(isConfirmedEplTransferHeadline('Chelsea reportedly monitoring Ligue 1 forward')).toBe(false);

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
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

    const dispatcher = { sendEmbed: vi.fn(async () => 'm1') };
    const emptyRes = await runEplTransferWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-18T00:00:00Z'),
      fetchConfirmedTransfers: async () => [],
      fetchGoogleNews: async () => [],
    });
    expect(emptyRes.sent).toBe(false);
    expect(dispatcher.sendEmbed).not.toHaveBeenCalled();

    const firstRes = await runEplTransferWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-18T00:00:00Z'),
      fetchConfirmedTransfers: async () => parsed,
      fetchGoogleNews: async () => [],
    });
    expect(firstRes.sent).toBe(true);
    expect(firstRes.itemCount).toBe(1);

    // Cross-stream dedup: article 901 must NOT repeat in the scheduled EPL news digest
    const matchRepo = new MatchRepository(db);
    const digestRes = await runEplNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-18T01:00:00Z'),
      fetchTeamNews: async () => [
        {
          itemKey: 'epl_news:359:901',
          source: 'espn',
          headline: 'Declan Rice signs new five-year Arsenal contract extension',
          url: 'https://www.espn.com/soccer/story/_/id/901',
          publishedAt: '2026-12-17T22:30:00Z',
        },
      ],
      fetchGoogleNews: async () => [],
    });
    expect(digestRes.sent).toBe(false);
    expect(dispatcher.sendEmbed).toHaveBeenCalledTimes(1);

    db.close();
  });

  it('dispatches Google News confirmed moves when ESPN is empty, alerts #health after 3 consecutive HTTP 404s, and chunks multi-team digests', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const settingsRepo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    const healthRepo = new HealthRepository(db);
    const newsRepo = new NewsRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
    settingsRepo.setHealthChannel('guild-1', 'ch-health', 'Justin');
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'epl',
      externalTeamId: '359',
      canonicalName: 'Arsenal',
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
      sendOwnerDm: vi.fn(async () => 'dm-1'),
    };
    const watchdog = new HealthWatchdog({
      guildId: 'guild-1',
      healthRepo,
      settingsRepo,
      dispatcher,
      logger: createLogger('silent'),
    });

    const fetchGoogleOk = vi.fn(async () => [
      {
        itemKey: 'epl_gnews:ars1',
        source: 'google_news' as const,
        headline: 'Official: Arsenal complete signing of defender on five-year contract',
        url: 'https://example.com/ars1',
        publishedAt: '2026-12-17T23:00:00Z',
      },
    ]);

    const t1 = new Date('2026-12-18T00:00:00Z');
    const res = await runEplTransferWatch({
      guildId: 'guild-1',
      subRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => t1,
      fetchConfirmedTransfers: async () => [],
      fetchGoogleNews: fetchGoogleOk,
    });

    expect(res.sent).toBe(true);
    expect(newsEmbeds).toHaveLength(1);
    expect(healthAlerts).toHaveLength(0);

    // Three consecutive HTTP 404 failures on Google News RSS alert #health while ESPN transfers remain healthy
    const fetch404 = vi.fn(async () => {
      throw new HttpFetchError(
        'HTTP 404 fetching https://news.google.com/rss/search?q=arsenal',
        404,
        'https://news.google.com/rss/search?q=arsenal',
        'Not Found'
      );
    });
    for (let i = 0; i < 3; i += 1) {
      await runEplTransferWatch({
        guildId: 'guild-1',
        subRepo,
        settingsRepo,
        newsRepo,
        dispatcher,
        logger: createLogger('silent'),
        watchdog,
        nowProvider: () => new Date(`2026-12-18T0${i + 1}:00:00Z`),
        fetchConfirmedTransfers: async () => [
          {
            itemKey: `epl_transfer:ok-${i}`,
            source: 'espn_transfer' as const,
            headline: `Arsenal complete signing #${i + 1} on permanent deal`,
            url: `https://www.espn.com/soccer/story/_/id/80${i}`,
            publishedAt: `2026-12-18T0${i}:30:00Z`,
          },
        ],
        fetchGoogleNews: fetch404,
      });
    }

    expect(healthAlerts).toHaveLength(1);
    const alertJson = healthAlerts[0]!.toJSON();
    expect(alertJson.title).toContain('epl-google-news-rss');
    expect(alertJson.fields?.some((f) => f.value.includes('Not Found / Gone'))).toBe(true);
    expect(healthRepo.getProviderHealth('espn-epl-news')?.consecutiveFailures).toBe(0);
    expect(newsEmbeds).toHaveLength(4);

    // Multi-team chunked digest auto-splits long fields & paginates embeds
    const longSections = Array.from({ length: 7 }, (_, tIdx) => ({
      teamId: String(300 + tIdx),
      teamName: `Premier League Club ${tIdx + 1}`,
      spoilerShieldActive: false,
      items: Array.from({ length: 5 }, (__, iIdx) => ({
        itemKey: `epl_news:${tIdx}:${iIdx}`,
        source: 'espn' as const,
        headline: `Club ${tIdx + 1} extended tactical matchday review, injury update, and manager press conference story #${iIdx + 1} ahead of weekend fixture`,
        url: `https://www.espn.com/soccer/story/_/id/900${tIdx}${iIdx}/long-tactical-premier-league-matchday-press-conference-story-slug-here`,
        publishedAt: '2026-12-17T22:00:00Z',
      })),
    }));
    const chunkedEmbeds = buildEplNewsDigestEmbeds({
      generatedAt: t1,
      sections: longSections,
    });
    expect(chunkedEmbeds.length).toBeGreaterThanOrEqual(2);
    expect(chunkedEmbeds.flatMap((e) => e.toJSON().fields ?? []).some((f) => f.name.endsWith('(cont.)'))).toBe(true);

    db.close();
  });
});
