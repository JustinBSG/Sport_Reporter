import fs from 'node:fs';
import path from 'node:path';
import type { AttachmentBuilder, EmbedBuilder } from 'discord.js';
import { MessageFlags } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleLolAutocomplete,
  handleLolCommand,
  type LolAutocompleteInteraction,
  type LolCommandInteraction,
} from '../src/discord/commands/lol.js';
import { createEmptyLolChartAssets } from '../src/providers/lol/lolAssets.js';
import {
  parseLolSeriesFromSources,
  type LolSeriesFixtureInput,
} from '../src/providers/lol/lolSeriesSummary.js';
import { parseLolStandings } from '../src/providers/lol/lolStandings.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURE_PATH = path.resolve(process.cwd(), 'tests/fixtures/lol-worlds-2026-blg-t1.json');

function makeLolInteraction(opts: {
  subcommand: string;
  strings?: Record<string, string>;
  integers?: Record<string, number>;
}) {
  let deferredFlags: number | undefined;
  let editedPayload:
    | { content?: string; embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] }
    | undefined;

  const interaction: LolCommandInteraction = {
    guildId: 'guild-1',
    user: { id: 'u1', username: 'Justin' },
    options: {
      getSubcommand: () => opts.subcommand,
      getString: (name: string) => opts.strings?.[name] ?? null,
      getInteger: (name: string) => opts.integers?.[name] ?? null,
    },
    deferReply: vi.fn(async (payload) => {
      deferredFlags = payload.flags;
    }),
    editReply: vi.fn(async (payload) => {
      editedPayload = payload;
    }),
  };

  return {
    interaction,
    getDeferredFlags: () => deferredFlags,
    getEdited: () => editedPayload,
  };
}

describe('/lol slash command & Riot standings', () => {
  it('parses Riot standings and renders /lol standings ephemerally', async () => {
    const parsed = parseLolStandings('lck', 'LCK', 'lck_split_3_2026', {
      data: {
        standings: [
          {
            stages: [
              {
                sections: [
                  {
                    rankings: [
                      {
                        ordinal: 2,
                        teams: [
                          {
                            code: 'T1',
                            name: 'T1',
                            record: { wins: 6, losses: 2 },
                          },
                        ],
                      },
                      {
                        ordinal: 1,
                        teams: [
                          {
                            code: 'GEN',
                            name: 'Gen.G Esports',
                            record: { wins: 8, losses: 0 },
                          },
                        ],
                      },
                    ],
                  },
                ],
              },
            ],
          },
        ],
      },
    });

    expect(parsed.rows[0]?.teamCode).toBe('GEN');
    expect(parsed.rows[0]?.winPct).toBe('1.000');
    expect(parsed.rows[1]?.teamCode).toBe('T1');
    expect(parsed.rows[1]?.winPct).toBe('.750');

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const req = makeLolInteraction({ subcommand: 'standings', strings: { league: 'lck' } });
    await handleLolCommand(req.interaction, {
      subRepo,
      logger: createLogger('silent'),
      standingsFetcher: async () => parsed,
    });

    expect(req.getDeferredFlags()).toBe(MessageFlags.Ephemeral);
    const fields = req.getEdited()?.embeds?.[0]?.toJSON().fields ?? [];
    expect(fields[0]?.value).toContain('WIN%');
    expect(fields[0]?.value).toContain('GEN');
    expect(fields[0]?.value).toContain('T1');
    db.close();
  });

  it('autocompletes LoL teams, serves /lol schedule, and renders BLG vs T1 /lol last (all games + MVP vs single game)', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const autoResponses: Array<Array<{ name: string; value: string }>> = [];
    const autoInteraction: LolAutocompleteInteraction = {
      options: { getFocused: () => ({ name: 'team', value: 'T1' }) },
      respond: vi.fn(async (choices) => {
        autoResponses.push(choices);
      }),
    };
    await handleLolAutocomplete(autoInteraction, subRepo);
    expect(autoResponses[0]?.some((c) => c.value === 't1')).toBe(true);

    const schedReq = makeLolInteraction({ subcommand: 'schedule', strings: { team: 'T1' } });
    await handleLolCommand(schedReq.interaction, {
      subRepo,
      logger: createLogger('silent'),
      scheduleFetcher: async () => [
        {
          leagueCode: 'lol',
          source: 'lol-riot',
          externalMatchId: 'm-next',
          dedupKey: 'lol:geng_vs_t1:90000',
          tournamentName: 'LCK — Week 1 (BO3)',
          homeTeamId: 't1',
          awayTeamId: 'geng',
          homeName: 'T1',
          awayName: 'Gen.G',
          scheduledStartUtc: '2026-12-20T08:00:00Z',
          status: 'SCHEDULED',
        },
      ],
    });
    expect(schedReq.getEdited()?.embeds?.[0]?.toJSON().description).toContain('T1 vs Gen.G');

    const fixture = JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as LolSeriesFixtureInput;
    const blgT1Series = parseLolSeriesFromSources(fixture);

    // Full series /lol last team:t1 -> 4 per-game PNGs + 1 Series MVP PNG = 5 attachments
    const lastAllReq = makeLolInteraction({ subcommand: 'last', strings: { team: 't1' } });
    await handleLolCommand(lastAllReq.interaction, {
      subRepo,
      logger: createLogger('silent'),
      scheduleFetcher: async () => [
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
      ],
      seriesSummaryFetcher: async () => blgT1Series,
      assetsLoader: async () => createEmptyLolChartAssets(),
    });
    expect(lastAllReq.getDeferredFlags()).toBe(MessageFlags.Ephemeral);
    expect(lastAllReq.getEdited()?.files?.map((f) => f.name)).toEqual([
      'lol-game-1.png',
      'lol-game-2.png',
      'lol-game-3.png',
      'lol-game-4.png',
      'lol-series-mvp.png',
    ]);

    // Single game filter /lol last team:t1 game:1 -> ONLY lol-game-1.png (NO MVP card)
    const lastG1Req = makeLolInteraction({
      subcommand: 'last',
      strings: { team: 't1' },
      integers: { game: 1 },
    });
    await handleLolCommand(lastG1Req.interaction, {
      subRepo,
      logger: createLogger('silent'),
      scheduleFetcher: async () => [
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
      ],
      seriesSummaryFetcher: async () => blgT1Series,
      assetsLoader: async () => createEmptyLolChartAssets(),
    });
    expect(lastG1Req.getEdited()?.files?.map((f) => f.name)).toEqual(['lol-game-1.png']);

    db.close();
  });
});
