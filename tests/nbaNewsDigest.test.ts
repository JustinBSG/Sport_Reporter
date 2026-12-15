import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { ChannelType, PermissionFlagsBits } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { MatchEvaluator } from '../src/core/matchEvaluator.js';
import { applyNewsSpoilerShield, runNbaNewsDigest } from '../src/core/nbaNewsDigest.js';
import { AdaptiveScheduler, getHktDigestSlotKey } from '../src/core/scheduler.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { exportConfigJson, importConfigJson } from '../src/db/backup.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleChannelCommand,
  type ChannelCommandInteraction,
  type PermissionCheckChannel,
} from '../src/discord/commands/channel.js';
import {
  parseNbaTeamNews,
  parseNbaTransactions,
  parseRssItems,
} from '../src/providers/nba/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

const FULL_PERMS = [
  PermissionFlagsBits.ViewChannel,
  PermissionFlagsBits.SendMessages,
  PermissionFlagsBits.EmbedLinks,
];

function makeTextChannel(id: string, name: string): PermissionCheckChannel {
  return {
    id,
    name,
    type: ChannelType.GuildText,
    permissionsFor: () => ({
      has: (flag: bigint) => FULL_PERMS.includes(flag),
    }),
  };
}

function makeChannelInteraction(opts: { subcommand: string; channel?: PermissionCheckChannel | null }) {
  const replies: Array<{ content?: string; embeds?: unknown[]; flags?: number }> = [];
  const interaction: ChannelCommandInteraction = {
    guildId: 'guild-1',
    guild: { members: { me: { id: 'bot-1' } } },
    user: { id: 'user-1', username: 'Justin' },
    member: { displayName: 'Justin' },
    options: {
      getSubcommand: () => opts.subcommand,
      getChannel: () => opts.channel ?? null,
      getString: () => null,
    },
    reply: vi.fn(async (payload) => {
      replies.push(payload);
    }),
  };
  return { interaction, replies };
}

describe('NBA News Digest (Feature 12)', () => {
  it('supports /channel news routing, resolveNewsChannel fallback, and backup export/import', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo = new SettingsRepository(db);
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    await handleChannelCommand(
      makeChannelInteraction({ subcommand: 'set', channel: makeTextChannel('ch-default', 'general') })
        .interaction,
      repo,
      createLogger('silent')
    );
    expect(repo.resolveNewsChannel('guild-1')).toBe('ch-default');
    repo.setLeagueChannelRoute('guild-1', 'epl', 'ch-epl', 'Justin');
    expect(repo.resolveNewsChannel('guild-1', 'epl')).toBe('ch-epl');
    expect(repo.resolveNewsChannel('guild-1')).toBe('ch-default');

    await handleChannelCommand(
      makeChannelInteraction({ subcommand: 'news', channel: makeTextChannel('ch-news', 'news') })
        .interaction,
      repo,
      createLogger('silent')
    );
    expect(repo.resolveNewsChannel('guild-1')).toBe('ch-news');
    expect(repo.resolveNewsChannel('guild-1', 'epl')).toBe('ch-news');

    const show = makeChannelInteraction({ subcommand: 'show' });
    await handleChannelCommand(show.interaction, repo, createLogger('silent'));
    const showJson = (show.replies[0]?.embeds?.[0] as EmbedBuilder).toJSON();
    expect(showJson.fields?.find((f) => f.name === 'News Digest Channel')?.value).toContain(
      '<#ch-news>'
    );

    const exported = exportConfigJson(repo, subRepo, 'guild-1', new Date('2026-12-15T12:00:00Z'));
    expect(exported).toContain('"newsChannelId": "ch-news"');

    const db2 = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const repo2 = new SettingsRepository(db2);
    const subRepo2 = new SubscriptionRepository(db2);
    importConfigJson(db2, repo2, subRepo2, 'guild-1', exported, { id: 'u1', name: 'Justin' });
    expect(repo2.resolveNewsChannel('guild-1')).toBe('ch-news');

    db.close();
    db2.close();
  });

  it('parses ESPN transactions, ESPN team news, and Google News RSS XML entities', () => {
    const txs = parseNbaTransactions({
      transactions: [
        {
          date: '2026-12-11T08:00Z',
          description:
            'Acquired F Michael Porter Jr., G Terance Mann and draft consideration from Brooklyn.',
          team: { id: '3', displayName: 'New Orleans Pelicans', abbreviation: 'NO' },
        },
      ],
    });
    expect(txs).toHaveLength(1);
    expect(txs[0]?.teamId).toBe('3');
    expect(txs[0]?.itemKey).toMatch(/^tx:3:2026-12-11T08:00:00\.000Z:/);

    const news = parseNbaTeamNews('13', {
      articles: [
        {
          id: 50789001,
          headline: 'Austin Reaves scores 31, Lakers hold off Pelicans 111-103 without Luka Doncic',
          published: '2026-12-15T05:44:32Z',
          links: { web: { href: 'https://www.espn.com/nba/recap/_/gameId/401910114' } },
        },
      ],
    });
    expect(news).toHaveLength(1);
    expect(news[0]?.itemKey).toBe('news:13:50789001');

    const rss = parseRssItems(`<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <item>
    <title><![CDATA[NBA's L2M Report Reveals Missed Call in Lakers&#39; Narrow Game - Bleacher Report]]></title>
    <link>https://news.google.com/rss/articles/l2m-123</link>
    <guid>guid-l2m-123</guid>
    <pubDate>Tue, 15 Dec 2026 17:09:56 GMT</pubDate>
    <source>Bleacher Report</source>
  </item>
</channel></rss>`);
    expect(rss).toHaveLength(1);
    expect(rss[0]?.title).toContain("Lakers' Narrow Game");
    expect(rss[0]?.source).toBe('Bleacher Report');
    expect(rss[0]?.publishedAt).toBe('2026-12-15T17:09:56.000Z');
  });

  it('applies 24h post-match spoiler shield on LAL vs NOP headline and deduplicates across runs', async () => {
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

    matchRepo.upsertScheduledMatch(
      {
        leagueCode: 'nba',
        source: 'espn',
        externalMatchId: '401910114',
        dedupKey: 'nba:401910114',
        tournamentName: 'NBA',
        homeTeamId: '13',
        awayTeamId: '3',
        homeName: 'Los Angeles Lakers',
        awayName: 'New Orleans Pelicans',
        scheduledStartUtc: '2026-12-15T03:00:00.000Z',
        status: 'FINAL',
      },
      'FINAL_SENT'
    );

    const spoilerHeadline =
      'Austin Reaves scores 31, Lakers hold off Pelicans 111-103 without Luka Doncic';
    expect(applyNewsSpoilerShield(spoilerHeadline, true)).toBe(`||${spoilerHeadline}||`);

    const sentEmbeds: EmbedBuilder[] = [];
    const dispatcher = {
      sendEmbed: vi.fn(async (_channelId: string, embed: EmbedBuilder) => {
        sentEmbeds.push(embed);
        return 'msg-news-1';
      }),
    };

    const now = new Date('2026-12-15T13:00:00Z'); // 21:00 HKT, ~10h after LAL vs NOP tipoff
    const first = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:test-1',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed two-way guard Nick Smith Jr. to NBA roster spot.',
          publishedAt: '2026-12-15T09:00:00Z',
        },
      ],
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:401910114',
          teamId: '13',
          headline: spoilerHeadline,
          description: null,
          url: 'https://www.espn.com/nba/recap/_/gameId/401910114',
          publishedAt: '2026-12-15T05:44:32Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });

    expect(first.sent).toBe(true);
    expect(first.channelId).toBe('ch-news');
    expect(first.itemCount).toBe(2);
    expect(sentEmbeds).toHaveLength(1);

    const digestJson = sentEmbeds[0]!.toJSON();
    expect(digestJson.color).toBe(0xe85d04);
    expect(digestJson.author?.name).toBe('🏀 NBA NEWS • Basketball');
    expect(digestJson.title).toContain('🏀 [NBA]');
    const fieldText = digestJson.fields?.[0]?.value ?? '';
    expect(fieldText).toContain(`||${spoilerHeadline}||`);
    const unmaskedFieldText = fieldText.replace(/\|\|[\s\S]*?\|\|/g, '');
    expect(unmaskedFieldText).not.toMatch(/\b\d+\s*[-–:]\s*\d+\b/);

    // Running again with the same feeds should skip because seen_news_items already recorded them.
    const second = await runNbaNewsDigest({
      guildId: 'guild-1',
      subRepo,
      matchRepo,
      settingsRepo,
      newsRepo,
      dispatcher,
      logger: createLogger('silent'),
      nowProvider: () => now,
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:test-1',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed two-way guard Nick Smith Jr. to NBA roster spot.',
          publishedAt: '2026-12-15T09:00:00Z',
        },
      ],
      fetchTeamNews: async () => [
        {
          itemKey: 'news:13:401910114',
          teamId: '13',
          headline: spoilerHeadline,
          description: null,
          url: 'https://www.espn.com/nba/recap/_/gameId/401910114',
          publishedAt: '2026-12-15T05:44:32Z',
        },
      ],
      fetchRefereeRss: async () => [],
    });

    expect(second.sent).toBe(false);
    expect(second.itemCount).toBe(0);
    expect(dispatcher.sendEmbed).toHaveBeenCalledTimes(1);

    db.close();
  });

  it('triggers scheduled news digest once per 09:00 HKT (01:00Z) and 21:00 HKT (13:00Z) window', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const matchRepo = new MatchRepository(db);
    const settingsRepo = new SettingsRepository(db);
    const logger = createLogger('silent');
    const evaluator = new MatchEvaluator(matchRepo, settingsRepo, { sendEmbed: async () => null }, logger);

    expect(getHktDigestSlotKey(new Date('2026-12-15T01:02:00Z'))).toBe('2026-12-15@09:00-HKT');
    expect(getHktDigestSlotKey(new Date('2026-12-15T13:04:00Z'))).toBe('2026-12-15@21:00-HKT');
    expect(getHktDigestSlotKey(new Date('2026-12-15T06:00:00Z'))).toBeNull();

    const onNewsDigest = vi.fn(async () => undefined);
    const scheduler = new AdaptiveScheduler({
      guildId: 'guild-1',
      providers: [],
      evaluator,
      onNewsDigest,
      logger,
    });

    // Outside digest window -> skipped
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-15T00:45:00Z'))).toBe(false);
    // 09:00 HKT -> fires once
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-15T01:01:00Z'))).toBe(true);
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-15T01:05:00Z'))).toBe(false);
    // 21:00 HKT -> fires once
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-15T13:02:00Z'))).toBe(true);
    expect(await scheduler.runNewsDigestIfDue(new Date('2026-12-15T13:08:00Z'))).toBe(false);

    expect(onNewsDigest).toHaveBeenCalledTimes(2);
    db.close();
  });
});
