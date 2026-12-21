import fs from 'node:fs';
import path from 'node:path';
import type { EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleValorantAutocomplete,
  handleValorantCommand,
  type ValorantCommandInteraction,
} from '../src/discord/commands/valorant.js';
import { createEmptyValorantChartAssets } from '../src/providers/valorant/valorantAssets.js';
import { parseVlrMatchHtml } from '../src/providers/valorant/valorantSeriesSummary.js';
import { fetchValorantStandings } from '../src/providers/valorant/valorantStandings.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function makeInteraction(
  sub: 'standings' | 'schedule' | 'last',
  strings: Record<string, string | null> = {},
  ints: Record<string, number | null> = {}
) {
  let replyPayload: { content?: string; embeds?: EmbedBuilder[]; files?: Array<{ name?: string | null }> } = {};
  const interaction: ValorantCommandInteraction = {
    guildId: 'g1',
    user: { id: 'u1', username: 'Justin' },
    options: {
      getSubcommand: () => sub,
      getString: (name) => strings[name] ?? null,
      getInteger: (name) => ints[name] ?? null,
    },
    deferReply: vi.fn(async () => undefined),
    editReply: vi.fn(async (payload) => {
      replyPayload = payload as typeof replyPayload;
    }),
  };
  return { interaction, getReply: () => replyPayload };
}

describe('/valorant slash command and Riot standings provider', () => {
  it('skips upcoming TBD-only Kickoff tournaments and returns real VCT standings', async () => {
    const fetcher = vi.fn(async (url: string) => {
      if (url.includes('getLeaguesForStandings')) {
        return {
          data: {
            leagues: [
              {
                id: '109974804058058602',
                slug: 'vct_pacific',
                name: 'VCT Pacific',
                tournaments: [{ id: 't-tbd-2027' }, { id: 't-real-2026' }],
              },
            ],
          },
        };
      }
      if (url.includes('tournamentId=t-tbd-2027')) {
        return {
          data: {
            standings: [
              {
                id: 't-tbd-2027',
                name: 'Kickoff 2027',
                scores: Array.from({ length: 12 }, (_, i) => ({
                  position: i + 1,
                  points: 0,
                  team: { id: '0', code: 'TBD', name: 'TBD' },
                })),
              },
            ],
          },
        };
      }
      return {
        data: {
          standings: [
            {
              id: 't-real-2026',
              name: 'Stage 2 2026',
              scores: [
                { position: 1, points: 11, team: { id: '1', code: 'PRX', name: 'Paper Rex' } },
                { position: 2, points: 8, team: { id: '2', code: 'T1', name: 'T1' } },
                { position: 3, points: 5, team: { id: '3', code: 'GEN', name: 'Gen.G' } },
                { position: 4, points: 3, team: { id: '4', code: 'DRX', name: 'KIWOOM DRX' } },
              ],
            },
          ],
        },
      };
    });

    const result = await fetchValorantStandings('vct_pacific', { apiKey: 'test', fetcher });
    expect(result.tournamentName).toBe('Stage 2 2026');
    expect(result.rows).toHaveLength(4);
    expect(result.rows[0]?.teamCode).toBe('PRX');
    expect(result.rows[0]?.points).toBe(11);
  });

  it('handles autocomplete, standings, spoiler-free schedule, and last with optional map filter', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    let choices: Array<{ name: string; value: string }> = [];
    await handleValorantAutocomplete(
      {
        options: { getFocused: () => ({ name: 'team', value: '100' }) },
        respond: async (c) => { choices = c; },
      },
      subRepo
    );
    expect(choices[0]?.value).toBe('100t');

    const logger = createLogger('silent');
    const st = makeInteraction('standings', { region: 'vct_pacific' });
    await handleValorantCommand(st.interaction, {
      subRepo,
      logger,
      standingsFetcher: async () => ({
        leagueSlug: 'vct_pacific',
        leagueName: 'VCT Pacific',
        tournamentName: 'Stage 2 2026',
        rows: [{ rank: 1, teamId: '1', teamCode: 'PRX', teamName: 'Paper Rex', points: 11 }],
      }),
    });
    expect(st.getReply().embeds?.[0]?.toJSON().title).toContain('VCT Pacific Standings');
    expect(st.getReply().embeds?.[0]?.toJSON().description).toContain('PRX');

    const sch = makeInteraction('schedule', { team: '100t' });
    await handleValorantCommand(sch.interaction, {
      subRepo,
      logger,
      nowProvider: () => new Date('2026-12-20T00:00:00Z'),
      scheduleFetcher: async () => [
        {
          leagueCode: 'valorant',
          source: 'valorant-riot',
          externalMatchId: 'm1',
          dedupKey: 'valorant:100t_vs_fnc:1',
          tournamentName: 'SEN City Classic',
          homeTeamId: '100t',
          awayTeamId: 'fnc',
          homeName: '100 Thieves',
          awayName: 'FNATIC',
          scheduledStartUtc: '2026-12-22T18:00:00Z',
          status: 'SCHEDULED',
        },
      ],
    });
    expect(sch.getReply().embeds?.[0]?.toJSON().description).toContain('100 Thieves vs FNATIC');

    const html = fs.readFileSync(
      path.join(FIXTURES_DIR, 'valorant-vlr-100t-fnc-2026.html'),
      'utf8'
    );
    const full = parseVlrMatchHtml(html, { matchId: 'vlr:803557' });
    const baseDeps = {
      subRepo,
      logger,
      scheduleFetcher: async () => [
        {
          leagueCode: 'valorant' as const,
          source: 'valorant-vlr',
          externalMatchId: 'vlr:803557',
          dedupKey: 'valorant:100t_vs_fnc:83001',
          tournamentName: full.tournamentName,
          homeTeamId: '100t',
          awayTeamId: 'fnc',
          homeName: '100 Thieves',
          awayName: 'FNATIC',
          scheduledStartUtc: full.scheduledStartUtc,
          status: 'FINAL' as const,
        },
      ],
      seriesSummaryFetcher: async () => full,
      assetsLoader: async () => createEmptyValorantChartAssets(),
    };

    const lastAll = makeInteraction('last', { team: '100t' });
    await handleValorantCommand(lastAll.interaction, baseDeps);
    expect(lastAll.getReply().files?.map((f) => f.name)).toEqual([
      'valorant-map-1-stats.png',
      'valorant-map-1-players.png',
      'valorant-map-2-stats.png',
      'valorant-map-2-players.png',
      'valorant-series-mvp.png',
    ]);

    const lastMap1 = makeInteraction('last', { team: '100t' }, { map: 1 });
    await handleValorantCommand(lastMap1.interaction, baseDeps);
    expect(lastMap1.getReply().files?.map((f) => f.name)).toEqual([
      'valorant-map-1-stats.png',
      'valorant-map-1-players.png',
      'valorant-map-1-mvp.png',
    ]);

    db.close();
  });
});
