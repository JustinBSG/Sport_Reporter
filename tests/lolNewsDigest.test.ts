import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import {
  applyLolNewsSpoilerShield,
  runLolNewsDigest,
} from '../src/core/lolNewsDigest.js';
import type { EmbedSender } from '../src/core/matchEvaluator.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  buildLolGoogleNewsQuery,
  parseLolRssFeed,
} from '../src/providers/lol/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

describe('Scheduled LoL Esports News Digest & Spoiler Shield', () => {
  it('builds disambiguated Google News queries, parses RSS & Reddit Atom feeds, and shields spoilers', () => {
    const query = buildLolGoogleNewsQuery('T1');
    expect(query).toContain('"T1"');
    expect(query).toContain('LCK');
    expect(query).toContain('Worlds');

    const googleXml = `<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>BLG beats T1 3-1 to reach Worlds 2026 Finals</title>
          <link>https://example.com/blg-t1</link>
          <pubDate>Mon, 09 Nov 2026 02:00:00 GMT</pubDate>
          <guid>gn-1</guid>
        </item>
      </channel></rss>`;
    const redditAtom = `<?xml version="1.0"?>
      <feed>
        <entry>
          <id>t3_abc</id>
          <title>Worlds 2026 Semifinal Post-Match Discussion</title>
          <link href="https://reddit.com/r/leagueoflegends/comments/abc" />
          <updated>2026-11-09T03:00:00Z</updated>
        </entry>
      </feed>`;

    const gItems = parseLolRssFeed(googleXml, 'google_news', 5);
    const rItems = parseLolRssFeed(redditAtom, 'reddit', 5);
    expect(gItems).toHaveLength(1);
    expect(gItems[0]?.itemKey).toMatch(/^lol_gnews:/);
    expect(rItems).toHaveLength(1);
    expect(rItems[0]?.itemKey).toMatch(/^lol_reddit:/);
    expect(rItems[0]?.url).toBe('https://reddit.com/r/leagueoflegends/comments/abc');

    expect(applyLolNewsSpoilerShield('BLG beats T1 3-1', false)).toBe('||BLG beats T1 3-1||');
    expect(applyLolNewsSpoilerShield('T1 Worlds Practice Interview', false)).toBe(
      'T1 Worlds Practice Interview'
    );
    expect(applyLolNewsSpoilerShield('T1 Worlds Practice Interview', true)).toBe(
      '||T1 Worlds Practice Interview||'
    );
  });

  it('dispatches LoL digest to #news with 24h spoiler shield and deduplicates across runs', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const newsRepo = new NewsRepository(db);

    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
    subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });
    settingsRepo.setNewsChannel('guild-1', 'chan-news', 'Justin');

    const now = new Date('2026-11-09T13:00:00Z');
    matchRepo.upsertScheduledMatch(
      {
        leagueCode: 'lol',
        source: 'lol-riot',
        externalMatchId: '115660540726095121',
        dedupKey: 'lol:blg_vs_t1:83000',
        tournamentName: 'Worlds — Semifinals (BO5)',
        homeTeamId: 'blg',
        awayTeamId: 't1',
        homeName: 'Bilibili Gaming',
        awayName: 'T1',
        scheduledStartUtc: '2026-11-08T22:00:00Z',
        status: 'FINAL',
      },
      'FINAL_SENT'
    );

    const sentEmbeds: EmbedBuilder[] = [];
    const dispatcher: EmbedSender = {
      sendEmbed: vi.fn(async (channelId, embed) => {
        expect(channelId).toBe('chan-news');
        sentEmbeds.push(embed);
        return 'msg-news-1';
      }),
    };

    const run = await runLolNewsDigest({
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
          headline: 'T1 reflects on Worlds Semifinals run',
          url: 'https://example.com/1',
          publishedAt: '2026-11-09T04:00:00Z',
        },
      ],
      fetchRedditNews: async () => [
        {
          itemKey: 'lol_reddit:1',
          source: 'reddit',
          headline: 'BLG defeats T1 3-1 post match thread',
          url: 'https://reddit.com/1',
          publishedAt: '2026-11-09T03:00:00Z',
        },
      ],
    });

    expect(run.sent).toBe(true);
    expect(run.itemCount).toBe(2);
    const json = sentEmbeds[0]!.toJSON();
    expect(json.author?.name).toBe('🎮 LOL ESPORTS NEWS • Esports');
    expect(json.fields?.[0]?.name).toContain('24h Spoiler Shield');
    expect(json.fields?.[0]?.value).toContain('||T1 reflects on Worlds Semifinals run||');
    expect(json.fields?.[0]?.value).toContain('||BLG defeats T1 3-1 post match thread||');

    // Second run with same items is deduplicated cleanly
    const secondRun = await runLolNewsDigest({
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
          headline: 'T1 reflects on Worlds Semifinals run',
          url: 'https://example.com/1',
          publishedAt: '2026-11-09T04:00:00Z',
        },
      ],
      fetchRedditNews: async () => [],
    });
    expect(secondRun.sent).toBe(false);

    db.close();
  });
});
