import fs from 'node:fs';
import path from 'node:path';
import type { AttachmentBuilder, EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  handleEplAutocomplete,
  handleEplCommand,
  type EplCommandInteraction,
} from '../src/discord/commands/epl.js';
import { parseEplStandings } from '../src/providers/espn/eplStandings.js';
import { parseEplMatchSummary } from '../src/providers/espn/eplSummary.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURE_PATH = path.resolve(
  process.cwd(),
  'tests/fixtures/espn-epl-arsenal-bournemouth-20261213.json'
);

function makeEplInteraction(subcommand: string, team: string | null = null): {
  interaction: EplCommandInteraction;
  edited: Array<{ content?: string; embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] }>;
} {
  const edited: Array<{ content?: string; embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] }> =
    [];
  const interaction: EplCommandInteraction = {
    guildId: 'guild-1',
    user: { id: 'u1', username: 'Justin' },
    options: {
      getSubcommand: () => subcommand,
      getString: (name) => (name === 'team' ? team : null),
    },
    deferReply: vi.fn(async () => undefined),
    editReply: vi.fn(async (payload) => {
      edited.push(payload);
    }),
  };
  return { interaction, edited };
}

describe('/epl Slash Command & ESPN Standings', () => {
  it('parses all 20 EPL clubs into Positions 1-10 and 11-20 fields within 1024 chars', async () => {
    const rawStandings = {
      name: 'English Premier League',
      children: [
        {
          name: 'English Premier League',
          standings: {
            seasonDisplayName: '2026/27 Premier League',
            entries: Array.from({ length: 20 }, (_, i) => ({
              team: {
                id: String(350 + i),
                displayName: i === 0 ? 'Arsenal' : `EPL Club ${i + 1}`,
                abbreviation: i === 0 ? 'ARS' : `C${i + 1}`,
              },
              stats: [
                { name: 'rank', value: i + 1 },
                { name: 'gamesPlayed', value: 15 },
                { name: 'wins', value: Math.max(0, 11 - Math.floor(i / 2)) },
                { name: 'ties', value: 3 },
                { name: 'losses', value: Math.floor(i / 2) + 1 },
                { name: 'pointDifferential', displayValue: `${15 - i * 2 >= 0 ? '+' : ''}${15 - i * 2}` },
                { name: 'points', value: 36 - i },
              ],
            })),
          },
        },
      ],
    };

    const parsed = parseEplStandings(rawStandings);
    expect(parsed.rows).toHaveLength(20);
    expect(parsed.rows[0]?.teamName).toBe('Arsenal');
    expect(parsed.rows[0]?.points).toBe(36);

    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const { interaction, edited } = makeEplInteraction('standings');
    await handleEplCommand(interaction, {
      subRepo,
      logger: createLogger('silent'),
      standingsFetcher: async () => parsed,
    });

    const embedJson = edited[0]?.embeds?.[0]?.toJSON();
    expect(embedJson?.title).toContain('English Premier League Standings');
    expect(embedJson?.fields).toHaveLength(2);
    expect(embedJson?.fields?.[0]?.name).toBe('Positions 1–10');
    expect(embedJson?.fields?.[0]?.value).toContain('Arsenal');
    expect(embedJson?.fields?.[1]?.name).toBe('Positions 11–20');
    expect(embedJson?.fields?.[0]?.value.length).toBeLessThanOrEqual(1024);
    expect(embedJson?.fields?.[1]?.value.length).toBeLessThanOrEqual(1024);

    db.close();
  });

  it('autocompletes EPL teams and serves /epl schedule + Arsenal vs Bournemouth /epl last graphs', async () => {
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);

    const choices: Array<{ name: string; value: string }> = [];
    await handleEplAutocomplete(
      {
        options: { getFocused: () => ({ name: 'team', value: 'arsenal' }) },
        respond: vi.fn(async (items) => {
          choices.push(...items);
        }),
      },
      subRepo
    );
    expect(choices.some((c) => c.value === '359' && c.name.includes('Arsenal'))).toBe(true);

    // /epl schedule
    const sched = makeEplInteraction('schedule', 'Arsenal');
    await handleEplCommand(sched.interaction, {
      subRepo,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-12T12:00:00Z'),
      scheduleFetcher: async () => [
        {
          leagueCode: 'epl',
          source: 'espn-epl',
          externalMatchId: '401878746',
          dedupKey: 'epl:401878746',
          tournamentName: 'English Premier League',
          homeTeamId: '359',
          awayTeamId: '349',
          homeName: 'Arsenal',
          awayName: 'AFC Bournemouth',
          scheduledStartUtc: '2026-12-13T14:00:00Z',
          status: 'SCHEDULED',
        },
      ],
    });
    expect(sched.edited[0]?.embeds?.[0]?.toJSON().description).toContain('Arsenal vs AFC Bournemouth');

    // /epl last
    const rawFixture = JSON.parse(fs.readFileSync(FIXTURE_PATH, 'utf8')) as unknown;
    const summary = parseEplMatchSummary(rawFixture, '401878746');
    const last = makeEplInteraction('last', 'ARS');
    await handleEplCommand(last.interaction, {
      subRepo,
      logger: createLogger('silent'),
      nowProvider: () => new Date('2026-12-15T12:00:00Z'),
      scoreboardDateFetcher: async (dateKey) =>
        dateKey === '20261213'
          ? [
              {
                leagueCode: 'epl',
                source: 'espn-epl',
                externalMatchId: '401878746',
                dedupKey: 'epl:401878746',
                tournamentName: 'English Premier League',
                homeTeamId: '359',
                awayTeamId: '349',
                homeName: 'Arsenal',
                awayName: 'AFC Bournemouth',
                scheduledStartUtc: '2026-12-13T14:00:00Z',
                status: 'FINAL',
              },
            ]
          : [],
      summaryFetcher: async () => summary,
    });

    expect(last.edited[0]?.embeds?.[0]?.toJSON().title).toContain('Arsenal 4 - 1 AFC Bournemouth');
    expect(last.edited[0]?.files).toHaveLength(2);
    db.close();
  });
});
