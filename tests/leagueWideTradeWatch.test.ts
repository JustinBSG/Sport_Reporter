import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { runCs2NewsDigest, runCs2RosterWatch } from '../src/core/cs2NewsDigest.js';
import { runEplTransferWatch } from '../src/core/eplNewsDigest.js';
import { createLogger } from '../src/core/logger.js';
import { runLolNewsDigest, runLolTradeWatch } from '../src/core/lolNewsDigest.js';
import { runNbaTradeWatch } from '../src/core/nbaNewsDigest.js';
import { runValorantNewsDigest, runValorantRosterWatch } from '../src/core/valorantNewsDigest.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { MatchRepository } from '../src/db/matches.js';
import { NewsRepository } from '../src/db/news.js';
import { SettingsRepository } from '../src/db/repositories.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  buildCs2LeagueRosterNewsQuery,
  fetchCs2LeagueRosterNewsRss,
} from '../src/providers/cs2/newsProvider.js';
import {
  buildEplLeagueTransferNewsQuery,
  fetchEplLeagueTransferNewsRss,
} from '../src/providers/epl/newsProvider.js';
import {
  buildLolLeagueRosterNewsQuery,
  fetchLolLeagueRosterNewsRss,
} from '../src/providers/lol/newsProvider.js';
import {
  buildValorantLeagueRosterNewsQuery,
  fetchValorantLeagueRosterNewsRss,
} from '../src/providers/valorant/newsProvider.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');

async function createTestContext() {
  const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
  const settingsRepo = new SettingsRepository(db);
  const subRepo = new SubscriptionRepository(db);
  const matchRepo = new MatchRepository(db);
  const newsRepo = new NewsRepository(db);
  subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
  settingsRepo.setNewsChannel('guild-1', 'ch-news', 'Justin');
  const sent: EmbedBuilder[] = [];
  const dispatcher = {
    sendEmbed: vi.fn(async (_ch: string, embed: EmbedBuilder) => {
      sent.push(embed);
      return `m${sent.length}`;
    }),
  };
  return {
    db,
    settingsRepo,
    subRepo,
    matchRepo,
    newsRepo,
    dispatcher,
    sent,
    logger: createLogger('silent'),
  };
}

describe('League-wide confirmed trade/signing watches gated by tracked league presence', () => {
  it('builds and parses league-wide RSS feeds for EPL, LoL, Valorant, and CS2', async () => {
    expect(buildEplLeagueTransferNewsQuery()).toContain('"Premier League"');
    expect(buildLolLeagueRosterNewsQuery()).toContain('LCK');
    expect(buildLolLeagueRosterNewsQuery()).toContain('LCP');
    expect(buildValorantLeagueRosterNewsQuery()).toContain('VCT');
    expect(buildCs2LeagueRosterNewsQuery()).toContain('HLTV');

    const rss = (title: string, guid: string) => `<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>${title}</title>
          <link>https://example.com/${guid}</link>
          <pubDate>Mon, 21 Dec 2026 02:00:00 GMT</pubDate>
          <guid>${guid}</guid>
        </item>
      </channel></rss>`;

    const eplItems = await fetchEplLeagueTransferNewsRss(10, async () =>
      rss('Official: Chelsea complete signing of midfielder', 'epl-1')
    );
    expect(eplItems).toHaveLength(1);
    expect(eplItems[0]?.itemKey).toMatch(/^epl_gnews:/);

    const lolItems = await fetchLolLeagueRosterNewsRss(10, async () =>
      rss('[Official] Gen.G signs new jungler for 2027', 'lol-1')
    );
    expect(lolItems).toHaveLength(1);
    expect(lolItems[0]?.itemKey).toMatch(/^lol_gnews:/);

    const valItems = await fetchValorantLeagueRosterNewsRss(10, async () =>
      rss('Official: FNATIC signs sentinel for VCT EMEA', 'val-1')
    );
    expect(valItems).toHaveLength(1);
    expect(valItems[0]?.itemKey).toMatch(/^val_gnews:/);

    const cs2Items = await fetchCs2LeagueRosterNewsRss(10, async () =>
      rss('Official: Vitality signs rifler ahead of IEM', 'cs2-1')
    );
    expect(cs2Items).toHaveLength(1);
    expect(cs2Items[0]?.itemKey).toMatch(/^cs2_gnews:/);
  });

  it('keeps all 5 leagues silent and skips all network fetches when a league has zero tracked teams', async () => {
    const ctx = await createTestContext();
    const now = new Date('2026-12-21T10:00:00Z');

    const nbaShams = vi.fn(async () => []);
    const nbaTx = vi.fn(async () => []);
    const eplEspn = vi.fn(async () => []);
    const eplLeague = vi.fn(async () => []);
    const eplTeam = vi.fn(async () => []);
    const lolLeague = vi.fn(async () => []);
    const lolTeam = vi.fn(async () => []);
    const valLeague = vi.fn(async () => []);
    const valTeam = vi.fn(async () => []);
    const cs2Hltv = vi.fn(async () => []);
    const cs2League = vi.fn(async () => []);
    const cs2Team = vi.fn(async () => []);

    const results = await Promise.all([
      runNbaTradeWatch({
        guildId: 'guild-1',
        subRepo: ctx.subRepo,
        settingsRepo: ctx.settingsRepo,
        newsRepo: ctx.newsRepo,
        dispatcher: ctx.dispatcher,
        logger: ctx.logger,
        nowProvider: () => now,
        fetchShamsBreaking: nbaShams,
        fetchTransactions: nbaTx,
      }),
      runEplTransferWatch({
        guildId: 'guild-1',
        subRepo: ctx.subRepo,
        settingsRepo: ctx.settingsRepo,
        newsRepo: ctx.newsRepo,
        dispatcher: ctx.dispatcher,
        logger: ctx.logger,
        nowProvider: () => now,
        fetchConfirmedTransfers: eplEspn,
        fetchLeagueTransferNews: eplLeague,
        fetchGoogleNews: eplTeam,
      }),
      runLolTradeWatch({
        guildId: 'guild-1',
        subRepo: ctx.subRepo,
        matchRepo: ctx.matchRepo,
        settingsRepo: ctx.settingsRepo,
        newsRepo: ctx.newsRepo,
        dispatcher: ctx.dispatcher,
        logger: ctx.logger,
        nowProvider: () => now,
        fetchLeagueRosterNews: lolLeague,
        fetchGoogleNews: lolTeam,
      }),
      runValorantRosterWatch({
        guildId: 'guild-1',
        subRepo: ctx.subRepo,
        matchRepo: ctx.matchRepo,
        settingsRepo: ctx.settingsRepo,
        newsRepo: ctx.newsRepo,
        dispatcher: ctx.dispatcher,
        logger: ctx.logger,
        nowProvider: () => now,
        fetchLeagueRosterNews: valLeague,
        fetchGoogleNews: valTeam,
      }),
      runCs2RosterWatch({
        guildId: 'guild-1',
        subRepo: ctx.subRepo,
        matchRepo: ctx.matchRepo,
        settingsRepo: ctx.settingsRepo,
        newsRepo: ctx.newsRepo,
        dispatcher: ctx.dispatcher,
        logger: ctx.logger,
        nowProvider: () => now,
        fetchHltvRss: cs2Hltv,
        fetchLeagueRosterNews: cs2League,
        fetchGoogleNews: cs2Team,
      }),
    ]);

    expect(results.every((r) => !r.sent && r.itemCount === 0)).toBe(true);
    expect(ctx.dispatcher.sendEmbed).not.toHaveBeenCalled();
    for (const fn of [
      nbaShams,
      nbaTx,
      eplEspn,
      eplLeague,
      eplTeam,
      lolLeague,
      lolTeam,
      valLeague,
      valTeam,
      cs2Hltv,
      cs2League,
      cs2Team,
    ]) {
      expect(fn).not.toHaveBeenCalled();
    }

    ctx.db.close();
  });

  it('posts ALL NBA official transactions (tracked + non-tracked) when at least one NBA team is tracked', async () => {
    const ctx = await createTestContext();
    ctx.subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'nba',
      externalTeamId: '13',
      canonicalName: 'Los Angeles Lakers',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const now = new Date('2026-12-21T13:00:00Z');
    const res = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => now,
      fetchShamsBreaking: async () => [],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:13:lal-1',
          teamId: '13',
          teamName: 'Los Angeles Lakers',
          teamAbbrev: 'LAL',
          description: 'Signed F Carson Cooper to a two-way contract.',
          publishedAt: '2026-12-21T08:00:00.000Z',
        },
        {
          itemKey: 'tx:2:bos-1',
          teamId: '2',
          teamName: 'Boston Celtics',
          teamAbbrev: 'BOS',
          description: 'Waived G Jordan Walsh.',
          publishedAt: '2026-12-21T09:00:00.000Z',
        },
        {
          itemKey: 'tx:7:den-old',
          teamId: '7',
          teamName: 'Denver Nuggets',
          teamAbbrev: 'DEN',
          description: 'Signed C Old Deal.',
          publishedAt: '2026-12-19T08:00:00.000Z',
        },
      ],
    });

    expect(res.sent).toBe(true);
    expect(res.itemCount).toBe(2);
    const fields = ctx.sent[0]!.toJSON().fields ?? [];
    const trackedField = fields.find((f) => f.name.includes('Los Angeles Lakers'));
    const leagueField = fields.find((f) => f.name === 'League — Official Transactions');
    expect(trackedField?.value).toContain('Carson Cooper');
    expect(leagueField?.value).toContain('**BOS** — Waived G Jordan Walsh.');
    expect(leagueField?.value).not.toContain('Old Deal');

    // Clause-level dedup also applies to non-tracked league transactions
    const res2 = await runNbaTradeWatch({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => new Date('2026-12-21T14:00:00Z'),
      fetchShamsBreaking: async () => [],
      fetchTransactions: async () => [
        {
          itemKey: 'tx:2:bos-dup',
          teamId: '2',
          teamName: 'Boston Celtics',
          teamAbbrev: 'BOS',
          description: 'Waived G Jordan Walsh.',
          publishedAt: '2026-12-21T13:30:00.000Z',
        },
      ],
    });
    expect(res2.sent).toBe(false);

    ctx.db.close();
  });

  it('posts league-wide confirmed EPL transfers from Google News without duplicating tracked clubs or ESPN moves', async () => {
    const ctx = await createTestContext();
    ctx.subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'epl',
      externalTeamId: '359',
      canonicalName: 'Arsenal',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const res = await runEplTransferWatch({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => new Date('2026-12-21T13:00:00Z'),
      fetchConfirmedTransfers: async () => [
        {
          itemKey: 'epl_transfer:901',
          source: 'espn_transfer',
          headline: 'Liverpool complete signing of defender on loan deal',
          url: 'https://www.espn.com/soccer/story/_/id/901',
          publishedAt: '2026-12-21T12:15:00Z',
        },
      ],
      fetchGoogleNews: async () => [
        {
          itemKey: 'epl_gnews:ars-1',
          source: 'google_news',
          headline: 'Official: Arsenal extend midfielder contract until 2030',
          url: 'https://example.com/ars-ext',
          publishedAt: '2026-12-21T12:20:00Z',
        },
      ],
      fetchLeagueTransferNews: async () => [
        {
          itemKey: 'epl_gnews:che-1',
          source: 'google_news',
          headline: 'Official: Chelsea complete signing of forward from Brighton',
          url: 'https://example.com/che-sign',
          publishedAt: '2026-12-21T12:30:00Z',
        },
        {
          itemKey: 'epl_gnews:ars-dup',
          source: 'google_news',
          headline: 'Arsenal extend midfielder contract until 2030 - Sky Sports',
          url: 'https://example.com/ars-ext-2',
          publishedAt: '2026-12-21T12:35:00Z',
        },
        {
          itemKey: 'epl_gnews:rumor-1',
          source: 'google_news',
          headline: 'Transfer talk: Tottenham reportedly monitoring winger?',
          url: 'https://example.com/tot-rumor',
          publishedAt: '2026-12-21T12:40:00Z',
        },
      ],
    });

    expect(res.sent).toBe(true);
    expect(res.itemCount).toBe(3);
    const fields = ctx.sent[0]!.toJSON().fields ?? [];
    const leagueField = fields.find((f) => f.name === 'Premier League — Confirmed Moves');
    const arsenalField = fields.find((f) => f.name.includes('Arsenal'));
    expect(leagueField?.value).toContain('Liverpool complete signing');
    expect(leagueField?.value).toContain('Chelsea complete signing');
    expect(leagueField?.value).not.toContain('Tottenham');
    expect(leagueField?.value).not.toContain('Arsenal extend');
    expect(arsenalField?.value).toContain('Arsenal extend midfielder contract');

    ctx.db.close();
  });

  it('posts league-wide confirmed LoL & Valorant roster moves in hourly watch only (not digests)', async () => {
    const ctx = await createTestContext();
    ctx.subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'lol',
      externalTeamId: 't1',
      canonicalName: 'T1',
      addedById: 'u1',
      addedByName: 'Justin',
    });
    ctx.subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'valorant',
      externalTeamId: 'prx',
      canonicalName: 'Paper Rex',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const now = new Date('2026-12-21T13:00:00Z');
    const lolWatch = await runLolTradeWatch({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      matchRepo: ctx.matchRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => now,
      fetchGoogleNews: async () => [
        {
          itemKey: 'lol_gnews:t1-1',
          source: 'google_news',
          headline: '[Official] T1 re-signs Faker through 2029',
          url: 'https://example.com/t1-faker',
          publishedAt: '2026-12-21T12:10:00Z',
        },
      ],
      fetchLeagueRosterNews: async () => [
        {
          itemKey: 'lol_gnews:geng-1',
          source: 'google_news',
          headline: '[Official] Gen.G signs Chovy to multi-year contract extension',
          url: 'https://example.com/geng-chovy',
          publishedAt: '2026-12-21T12:20:00Z',
        },
        {
          itemKey: 'lol_gnews:t1-dup',
          source: 'google_news',
          headline: 'T1 re-signs Faker through 2029 - Sheep Esports',
          url: 'https://example.com/t1-faker-dup',
          publishedAt: '2026-12-21T12:25:00Z',
        },
        {
          itemKey: 'lol_gnews:rumor',
          source: 'google_news',
          headline: 'Rumor: BLG in talks with LCK top laner?',
          url: 'https://example.com/blg-rumor',
          publishedAt: '2026-12-21T12:30:00Z',
        },
      ],
    });
    expect(lolWatch.sent).toBe(true);
    expect(lolWatch.itemCount).toBe(2);
    const lolFields = ctx.sent[0]!.toJSON().fields ?? [];
    expect(lolFields.find((f) => f.name === 'T1')?.value).toContain('Faker');
    expect(lolFields.find((f) => f.name === 'LoL Esports — Confirmed Moves')?.value).toContain('Gen.G');

    const lolLeagueInDigest = vi.fn(async () => [
      {
        itemKey: 'lol_gnews:digest-should-skip',
        source: 'google_news' as const,
        headline: '[Official] G2 signs support',
        url: 'https://example.com/g2',
        publishedAt: '2026-12-21T12:40:00Z',
      },
    ]);
    await runLolNewsDigest({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      matchRepo: ctx.matchRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => new Date('2026-12-21T14:00:00Z'),
      fetchGoogleNews: async () => [],
      fetchLeagueRosterNews: lolLeagueInDigest,
    });
    expect(lolLeagueInDigest).not.toHaveBeenCalled();

    const valWatch = await runValorantRosterWatch({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      matchRepo: ctx.matchRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => now,
      fetchGoogleNews: async () => [],
      fetchLeagueRosterNews: async () => [
        {
          itemKey: 'val_gnews:fnc-1',
          source: 'google_news',
          headline: 'Official: FNATIC signs new controller for VCT 2027',
          url: 'https://example.com/fnc',
          publishedAt: '2026-12-21T12:20:00Z',
        },
        {
          itemKey: 'val_gnews:rumor',
          source: 'google_news',
          headline: 'Rumor: Sentinels exploring tryouts with EMEA duelist?',
          url: 'https://example.com/sen-rumor',
          publishedAt: '2026-12-21T12:25:00Z',
        },
      ],
    });
    expect(valWatch.sent).toBe(true);
    expect(valWatch.itemCount).toBe(1);
    const valFields = ctx.sent[1]!.toJSON().fields ?? [];
    expect(valFields.find((f) => f.name === 'Valorant Esports — Confirmed Moves')?.value).toContain(
      'FNATIC'
    );

    const valLeagueInDigest = vi.fn(async () => []);
    await runValorantNewsDigest({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      matchRepo: ctx.matchRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => new Date('2026-12-21T14:00:00Z'),
      fetchGoogleNews: async () => [],
      fetchLeagueRosterNews: valLeagueInDigest,
    });
    expect(valLeagueInDigest).not.toHaveBeenCalled();

    ctx.db.close();
  });

  it('posts league-wide CS2 confirmed roster moves from HLTV and Google News in hourly watch only', async () => {
    const ctx = await createTestContext();
    ctx.subRepo.addSubscription({
      guildId: 'guild-1',
      leagueCode: 'cs2',
      externalTeamId: 'navi',
      canonicalName: 'Natus Vincere',
      addedById: 'u1',
      addedByName: 'Justin',
    });

    const now = new Date('2026-12-21T13:00:00Z');
    const watch = await runCs2RosterWatch({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      matchRepo: ctx.matchRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => now,
      fetchHltvRss: async () => [
        {
          itemKey: 'cs2_hltv:navi-1',
          source: 'hltv_rss',
          headline: 'Official: Natus Vincere signs new anchor for 2027 season',
          url: 'https://www.hltv.org/news/1/navi',
          publishedAt: '2026-12-21T12:10:00Z',
        },
        {
          itemKey: 'cs2_hltv:faze-1',
          source: 'hltv_rss',
          headline: 'Official: FaZe signs star AWPer for 2027',
          url: 'https://www.hltv.org/news/2/faze',
          publishedAt: '2026-12-21T12:20:00Z',
        },
        {
          itemKey: 'cs2_hltv:rumor-1',
          source: 'hltv_rss',
          headline: 'Report: MOUZ in talks with academy rifler',
          url: 'https://www.hltv.org/news/3/mouz',
          publishedAt: '2026-12-21T12:25:00Z',
        },
      ],
      fetchGoogleNews: async () => [],
      fetchLeagueRosterNews: async () => [
        {
          itemKey: 'cs2_gnews:faze-dup',
          source: 'google_news',
          headline: 'FaZe signs star AWPer for 2027 - HLTV.org',
          url: 'https://news.google.com/rss/articles/faze-dup',
          publishedAt: '2026-12-21T12:22:00Z',
        },
        {
          itemKey: 'cs2_gnews:vit-1',
          source: 'google_news',
          headline: 'Official: Vitality bench veteran support ahead of Spring',
          url: 'https://example.com/vit-bench',
          publishedAt: '2026-12-21T12:30:00Z',
        },
      ],
    });

    expect(watch.sent).toBe(true);
    expect(watch.itemCount).toBe(3);
    const fields = ctx.sent[0]!.toJSON().fields ?? [];
    expect(fields.find((f) => f.name === 'Natus Vincere')?.value).toContain('Natus Vincere');
    const leagueValue = fields.find((f) => f.name === 'CS2 — Confirmed Moves')?.value ?? '';
    expect(leagueValue).toContain('FaZe signs star AWPer');
    expect(leagueValue).toContain('Vitality bench veteran support');
    expect(leagueValue).not.toContain('MOUZ');
    expect(leagueValue).not.toContain('Natus Vincere');

    // Digest stays strictly per tracked team and does not call league roster feed
    const cs2LeagueInDigest = vi.fn(async () => []);
    const digest = await runCs2NewsDigest({
      guildId: 'guild-1',
      subRepo: ctx.subRepo,
      matchRepo: ctx.matchRepo,
      settingsRepo: ctx.settingsRepo,
      newsRepo: ctx.newsRepo,
      dispatcher: ctx.dispatcher,
      logger: ctx.logger,
      nowProvider: () => new Date('2026-12-21T14:00:00Z'),
      fetchHltvRss: async () => [
        {
          itemKey: 'cs2_hltv:g2-digest',
          source: 'hltv_rss',
          headline: 'G2 wins opening match at IEM',
          url: 'https://www.hltv.org/news/4/g2',
          publishedAt: '2026-12-21T13:30:00Z',
        },
      ],
      fetchGoogleNews: async () => [],
      fetchLeagueRosterNews: cs2LeagueInDigest,
    });
    expect(digest.sent).toBe(false);
    expect(cs2LeagueInDigest).not.toHaveBeenCalled();

    ctx.db.close();
  });
});
