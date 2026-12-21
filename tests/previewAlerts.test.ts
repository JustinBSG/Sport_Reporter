import fs from 'node:fs';
import path from 'node:path';
import { Routes } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import {
  buildLolNewsPreview,
  buildNbaNewsPreview,
  buildSampleEmbeds,
  parsePreviewArgs,
  sendPreviewEmbeds,
  type RestPoster,
} from '../src/scripts/previewAlerts.js';

const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function readJsonFixture(name: string): unknown {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES_DIR, name), 'utf8')) as unknown;
}

describe('previewAlerts CLI helpers', () => {
  it('parses league and dry-run flags while preserving send-by-default behavior', () => {
    expect(parsePreviewArgs(['nba'])).toEqual({ target: 'nba', league: 'nba', dryRun: false });
    expect(parsePreviewArgs(['epl', 'send'])).toEqual({ target: 'epl', league: 'epl', dryRun: false });
    expect(parsePreviewArgs(['lol'])).toEqual({ target: 'lol', league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['worlds'])).toEqual({ target: 'worlds', league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['ewc'])).toEqual({ target: 'ewc', league: 'lol', dryRun: false });
    expect(parsePreviewArgs(['nba', 'dry-run'])).toEqual({
      target: 'nba',
      league: 'nba',
      dryRun: true,
    });
    expect(parsePreviewArgs(['--league', 'epl', '--dry-run'])).toEqual({
      target: 'epl',
      league: 'epl',
      dryRun: true,
    });
  });

  it('builds spoiler-safe LoL, Worlds, and EWC preview embeds via injected live-path fetchers', async () => {
    const leagues = readJsonFixture('lol-riot-leagues.json');
    const lckSchedule = readJsonFixture('lol-riot-schedule.json');
    const worldsSchedule = readJsonFixture('lol-worlds-semifinals.json');
    const teamsMap = readJsonFixture('lol-riot-teams.json') as Record<string, unknown>;
    const lpMatches = readJsonFixture('lol-leaguepedia-matches.json');
    const lpRosters = readJsonFixture('lol-leaguepedia-rosters.json');

    const worldsRosters = {
      cargoquery: [
        {
          title: {
            Team: 'Bilibili Gaming',
            OverviewPage: '2026 Season World Championship/Main Event',
            RosterLinks:
              'Bin (Chen Ze-Bin);;Xun;;Knight (Zhuo Ding);;Viper (Park Do-hyeon);;ON;;Daeny',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support;;Coach',
          },
        },
        {
          title: {
            Team: 'T1',
            OverviewPage: '2026 Season World Championship/Main Event',
            RosterLinks:
              'Doran (Choi Hyeon-jun);;Oner;;Faker;;Peyz;;Keria;;Tom (Im Jae-hyeon)',
            Roles: 'Top;;Jungle;;Mid;;Bot;;Support;;Coach',
          },
        },
      ],
    };

    const riotFetcher = async (url: string) => {
      if (url.includes('getLeagues')) return leagues;
      if (url.includes('leagueId=98767991310872058')) return lckSchedule;
      if (url.includes('leagueId=98767975604431411')) return worldsSchedule;
      if (url.includes('getTeams') && url.includes('id=t1')) return teamsMap['t1'];
      if (url.includes('getTeams') && url.includes('id=gen-g')) return teamsMap['gen-g'];
      if (url.includes('getTeams') && url.includes('id=bilibili-gaming')) {
        return teamsMap['bilibili-gaming'];
      }
      return { data: { schedule: { events: [] } } };
    };

    const lol = await buildSampleEmbeds('lol', {
      riotFetcher,
      leaguepediaFetcher: async () => ({ cargoquery: [] }),
      minIntervalMs: 0,
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });
    expect(lol.preGameEmbed.toJSON().title).toContain('T1 vs Gen.G Esports');
    expect(lol.finalEmbed.toJSON().description).toContain(
      '||Winner: kt Rolster — kt Rolster 2 - 1 Hanwha Life Esports||'
    );

    const worlds = await buildSampleEmbeds('worlds', {
      riotFetcher,
      leaguepediaFetcher: async () => worldsRosters,
      minIntervalMs: 0,
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });
    expect(worlds.preGameEmbed.toJSON().title).toBe(
      '🎮 [Worlds — Semifinals (BO5)] BILIBILI GAMING vs T1 — Pre-Game'
    );
    expect(worlds.finalEmbed.toJSON().title).toBe(
      '🎮 [Worlds — Semifinals (BO5)] BILIBILI GAMING vs T1 — Final Result'
    );
    expect(worlds.finalEmbed.toJSON().description).toContain(
      '||Winner: BILIBILI GAMING — BILIBILI GAMING 3 - 1 T1||'
    );
    const worldsFields = worlds.preGameEmbed.toJSON().fields ?? [];
    expect(worldsFields[0]?.value).toContain('Bin (TOP)');
    expect(worldsFields[0]?.value).toContain('Xun (JUNGLE)');
    expect(worldsFields[0]?.value).toContain('Knight (MID)');
    expect(worldsFields[0]?.value).toContain('Viper (BOTTOM)');
    expect(worldsFields[0]?.value).toContain('ON (SUPPORT)');
    expect(worldsFields[1]?.value).toContain('Doran (TOP)');
    expect(worldsFields[1]?.value).toContain('Oner (JUNGLE)');
    expect(worldsFields[1]?.value).toContain('Faker (MID)');
    expect(worldsFields[1]?.value).toContain('Peyz (BOTTOM)');
    expect(worldsFields[1]?.value).toContain('Keria (SUPPORT)');

    const ewc = await buildSampleEmbeds('ewc', {
      riotFetcher,
      leaguepediaFetcher: async (url: string) =>
        url.includes('TournamentRosters') ? lpRosters : lpMatches,
      minIntervalMs: 0,
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });
    expect(ewc.preGameEmbed.toJSON().title).toBe(
      '🎮 [Esports World Cup 2026 — Semifinals (BO3)] T1 vs G2 Esports — Pre-Game'
    );
    expect(ewc.finalEmbed.toJSON().title).toBe(
      '🎮 [Esports World Cup 2026 — Semifinals (BO3)] T1 vs G2 Esports — Final Result'
    );
    expect(ewc.finalEmbed.toJSON().description).toContain(
      '||Winner: T1 — T1 2 - 1 G2 Esports||'
    );
  });

  it('posts both NBA pre-game and spoiler-safe final embeds via stateless Discord REST', async () => {
    const nbaScoreboard = readJsonFixture('espn-nba-scoreboard.json');
    const nbaSummary = readJsonFixture('espn-nba-summary.json');

    const { preGameEmbed, finalEmbed } = await buildSampleEmbeds('nba', {
      espnFetcher: async (url: string) => (url.includes('summary') ? nbaSummary : nbaScoreboard),
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });
    const post = vi.fn(async () => ({ id: 'msg-1' }));
    const rest: RestPoster = { post };

    await sendPreviewEmbeds(rest, 'chan-123', preGameEmbed, finalEmbed);

    expect(post).toHaveBeenCalledTimes(2);
    expect(post).toHaveBeenNthCalledWith(1, Routes.channelMessages('chan-123'), {
      body: { embeds: [preGameEmbed.toJSON()] },
    });
    expect(post).toHaveBeenNthCalledWith(2, Routes.channelMessages('chan-123'), {
      body: { embeds: [finalEmbed.toJSON()] },
    });
  });

  it('filters outdated news in preview builders and returns null when no items fall in the 12h window', async () => {
    const now = new Date('2026-12-21T13:00:00Z');

    const nbaPartial = await buildNbaNewsPreview({
      nowProvider: () => now,
      espnFetcher: async () => ({
        articles: [
          {
            id: 50846167,
            headline: 'Fresh Lakers preview',
            published: '2026-12-21T07:00:00Z',
            links: { web: { href: 'https://www.espn.com/nba/preview?gameId=401910167' } },
          },
          {
            id: 50841199,
            headline: 'Stale Lakers article from 14h ago',
            published: '2026-12-20T23:00:00Z',
            links: { web: { href: 'https://www.espn.com/nba/story/_/id/50841199' } },
          },
        ],
      }),
      rssFetcher: async () => `<?xml version="1.0"?><rss><channel>
        <item>
          <title>Old L2M report</title>
          <link>https://news.google.com/rss/articles/old-l2m</link>
          <pubDate>Thu, 17 Dec 2026 22:58:51 GMT</pubDate>
          <guid>old-l2m</guid>
        </item>
      </channel></rss>`,
    });
    expect(nbaPartial.newsEmbed).not.toBeNull();
    const nbaFields = nbaPartial.newsEmbed!.toJSON().fields ?? [];
    expect(nbaFields.some((f) => f.value.includes('Fresh Lakers preview'))).toBe(true);
    expect(nbaFields.some((f) => f.value.includes('Stale Lakers article'))).toBe(false);
    expect(nbaFields.some((f) => f.name.includes('Last Two Minute'))).toBe(false);

    const lolEmpty = await buildLolNewsPreview({
      nowProvider: () => now,
      rssFetcher: async () => `<?xml version="1.0"?><rss><channel>
        <item>
          <title>Stale T1 article from 14h ago</title>
          <link>https://news.google.com/rss/articles/stale-t1</link>
          <pubDate>Sun, 20 Dec 2026 22:48:46 GMT</pubDate>
          <guid>stale-t1</guid>
        </item>
      </channel></rss>`,
    });
    expect(lolEmpty.newsEmbed).toBeNull();
  });
});
