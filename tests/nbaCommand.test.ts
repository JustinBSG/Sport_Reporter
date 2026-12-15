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
  handleNbaAutocomplete,
  handleNbaCommand,
  type NbaAutocompleteInteraction,
  type NbaCommandInteraction,
} from '../src/discord/commands/nba.js';
import { parseNbaStandings } from '../src/providers/espn/nbaStandings.js';
import { parseNbaGameSummary } from '../src/providers/espn/nbaSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURE_PATH = path.resolve(
  process.cwd(),
  'tests/fixtures/espn-nba-lakers-pelicans-20261215.json'
);

function makeNbaInteraction(opts: {
  subcommand: string;
  strings?: Record<string, string>;
}) {
  let deferredFlags: number | undefined;
  let editedPayload:
    | { content?: string; embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] }
    | undefined;

  const interaction: NbaCommandInteraction = {
    guildId: 'guild-1',
    user: { id: 'u1', username: 'Justin' },
    options: {
      getSubcommand: () => opts.subcommand,
      getString: (name: string) => opts.strings?.[name] ?? null,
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

describe('/nba slash command & standings (Feature 13)', () => {
  it('sorts ESPN conference standings by playoffSeed and renders /nba standings ephemerally', async () => {
    const parsed = parseNbaStandings({
      children: [
        {
          name: 'Eastern Conference',
          standings: {
            entries: [
              {
                team: { id: '15', displayName: 'Milwaukee Bucks', abbreviation: 'MIL' },
                stats: [
                  { name: 'wins', value: 5 },
                  { name: 'losses', value: 22 },
                  { name: 'playoffSeed', value: 15 },
                  { name: 'winPercent', displayValue: '.185' },
                  { name: 'gamesBehind', displayValue: '13.5' },
                  { name: 'streak', displayValue: 'L4' },
                  { name: 'Last Ten Games', displayValue: '4-6' },
                ],
              },
              {
                team: { id: '2', displayName: 'Boston Celtics', abbreviation: 'BOS' },
                stats: [
                  { name: 'wins', value: 20 },
                  { name: 'losses', value: 6 },
                  { name: 'playoffSeed', value: 1 },
                  { name: 'winPercent', displayValue: '.769' },
                  { name: 'gamesBehind', displayValue: '-' },
                  { name: 'streak', displayValue: 'W5' },
                  { name: 'Last Ten Games', displayValue: '8-2' },
                ],
              },
            ],
          },
        },
        {
          name: 'Western Conference',
          standings: {
            entries: [
              {
                team: { id: '13', displayName: 'Los Angeles Lakers', abbreviation: 'LAL' },
                stats: [
                  { name: 'wins', value: 19 },
                  { name: 'losses', value: 7 },
                  { name: 'playoffSeed', value: 2 },
                  { name: 'winPercent', displayValue: '.731' },
                  { name: 'gamesBehind', displayValue: '1.5' },
                  { name: 'streak', displayValue: 'W2' },
                  { name: 'Last Ten Games', displayValue: '7-3' },
                ],
              },
            ],
          },
        },
      ],
    });

    expect(parsed.east[0]?.abbreviation).toBe('BOS');
    expect(parsed.east[1]?.abbreviation).toBe('MIL');
    expect(parsed.west[0]?.abbreviation).toBe('LAL');

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const req = makeNbaInteraction({ subcommand: 'standings', strings: { conference: 'east' } });
    await handleNbaCommand(req.interaction, {
      subRepo,
      logger: createLogger('silent'),
      standingsFetcher: async () => parsed,
    });

    expect(req.getDeferredFlags()).toBe(MessageFlags.Ephemeral);
    const fields = req.getEdited()?.embeds?.[0]?.toJSON().fields ?? [];
    expect(fields).toHaveLength(1);
    expect(fields[0]?.name).toBe('Eastern Conference');
    expect(fields[0]?.value).toContain('WIN%');
    expect(fields[0]?.value).not.toContain('PCT');
    expect(fields[0]?.value).toContain('BOS');
    db.close();
  });

  it('autocompletes NBA teams and returns spoiler-free /nba schedule plus LAL vs NOP /nba last graphs', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const autoResponses: Array<Array<{ name: string; value: string }>> = [];
    const autoInteraction: NbaAutocompleteInteraction = {
      options: { getFocused: () => ({ name: 'team', value: 'Lakers' }) },
      respond: vi.fn(async (choices) => {
        autoResponses.push(choices);
      }),
    };
    await handleNbaAutocomplete(autoInteraction, subRepo);
    expect(autoResponses[0]?.some((c) => c.value === '13')).toBe(true);

    const scheduleReq = makeNbaInteraction({
      subcommand: 'schedule',
      strings: { team: 'Lakers' },
    });
    await handleNbaCommand(scheduleReq.interaction, {
      subRepo,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-16T01:00:00Z'),
      scheduleFetcher: async () => [
        {
          leagueCode: 'nba',
          source: 'espn',
          externalMatchId: '401910129',
          dedupKey: 'nba:401910129',
          tournamentName: 'NBA',
          homeTeamId: '16',
          awayTeamId: '13',
          homeName: 'Minnesota Timberwolves',
          awayName: 'Los Angeles Lakers',
          scheduledStartUtc: '2026-12-18T02:30:00Z',
          status: 'SCHEDULED',
        },
      ],
    });
    const schedJson = scheduleReq.getEdited()?.embeds?.[0]?.toJSON();
    expect(schedJson?.description).toContain('Los Angeles Lakers @ Minnesota Timberwolves');

    const rawFixture: unknown = JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8'));
    const lakersSummary = parseNbaGameSummary(rawFixture, '401910114');

    const lastReq = makeNbaInteraction({
      subcommand: 'last',
      strings: { team: '13', player: 'Austin Reaves' },
    });
    await handleNbaCommand(lastReq.interaction, {
      subRepo,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-16T01:00:00Z'),
      scoreboardDateFetcher: async (dateKey) =>
        dateKey === '20261215'
          ? [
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
                scheduledStartUtc: '2026-12-15T03:00:00Z',
                status: 'FINAL',
              },
            ]
          : [],
      summaryFetcher: async (eventId) => {
        expect(eventId).toBe('401910114');
        return lakersSummary;
      },
    });

    expect(lastReq.getDeferredFlags()).toBe(MessageFlags.Ephemeral);
    const edited = lastReq.getEdited();
    expect(edited?.files).toHaveLength(3);
    const boxJson = edited?.embeds?.[0]?.toJSON();
    expect(boxJson?.footer?.text).toContain('Austin Reaves');
    expect(boxJson?.description).toContain('111');
    expect(boxJson?.description).toContain('103');
    for (const file of edited?.files ?? []) {
      const buf = file.attachment as Buffer;
      expect(buf.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
    }

    db.close();
  });
});
