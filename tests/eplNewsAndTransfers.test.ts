import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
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
  isSoccerRedditOnCooldown,
  parseEplConfirmedTransfers,
  resetSoccerRedditCooldownForTests,
} from '../src/providers/epl/newsProvider.js';
import { HttpFetchError } from '../src/providers/http.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('EPL News Digest & Hourly Confirmed Transfer Watch', () => {
  afterEach(() => {
    resetSoccerRedditCooldownForTests();
  });

  it('filters confirmed transfers/signings strictly (zero rumors) and stays silent when 0 unseen items exist', async () => {
    const parsed = parseEplConfirmedTransfers({
      articles: [
        {
          id: 901,
          type: 'HeadlineNews',
          headline: 'Declan Rice signs new five-year Arsenal contract extension',
          published: '2026-12-17T10:00:00Z',
          links: { web: { href: 'https://www.espn.com/soccer/story/_/id/901' } },
        },
        {
          id: 902,
          type: 'Story',
          headline: 'Transfer talk: Could Arsenal sign a new striker in January?',
          published: '2026-12-17T11:00:00Z',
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
      fetchSubredditRss: async () => [],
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
      fetchSubredditRss: async () => [],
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
          publishedAt: '2026-12-17T10:00:00Z',
        },
      ],
      fetchSubredditRss: async () => [],
      fetchGoogleNews: async () => [],
    });
    expect(digestRes.sent).toBe(false);
    expect(dispatcher.sendEmbed).toHaveBeenCalledTimes(1);

    db.close();
  });

  it('alerts #health silently on r/soccer HTTP 429, enters 2h cooldown, falls back to Google News, and chunks multi-team digests', async () => {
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

    const fetch429 = vi.fn(async () => {
      throw new HttpFetchError('Reddit rate limited', 429, 'Too Many Requests');
    });
    const fetchGoogle = vi.fn(async () => [
      {
        itemKey: 'epl_gnews:ars1',
        source: 'google_news' as const,
        headline: 'Official: Arsenal complete signing of defender on five-year contract',
        url: 'https://example.com/ars1',
        publishedAt: '2026-12-17T20:00:00Z',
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
      fetchSubredditRss: fetch429,
      fetchGoogleNews: fetchGoogle,
    });

    expect(healthAlerts).toHaveLength(1);
    expect(healthAlerts[0]?.toJSON().title).toContain('epl-reddit-rss');
    expect(isSoccerRedditOnCooldown(new Date('2026-12-18T01:00:00Z'))).toBe(true);
    expect(res.sent).toBe(true);
    expect(newsEmbeds).toHaveLength(1);

    // Cooldown skips Reddit on next digest run
    const skippedReddit = vi.fn(async () => []);
    await runEplNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      watchdog,
      nowProvider: () => new Date('2026-12-18T01:00:00Z'),
      fetchTeamNews: async () => [],
      fetchSubredditRss: skippedReddit,
      fetchGoogleNews: async () => [],
    });
    expect(skippedReddit).not.toHaveBeenCalled();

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
