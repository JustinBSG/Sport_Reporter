import fs from 'node:fs';
import path from 'node:path';
import type { AttachmentBuilder, EmbedBuilder } from 'discord.js';
import { describe, expect, it, vi } from 'vitest';
import { createLogger } from '../src/core/logger.js';
import { DEFAULT_TEAM_CATALOG } from '../src/data/seedCatalog.js';
import { initDatabase } from '../src/db/database.js';
import { SubscriptionRepository } from '../src/db/subscriptions.js';
import {
  cs2CommandData,
  handleCs2Autocomplete,
  handleCs2Command,
  type Cs2AutocompleteInteraction,
  type Cs2CommandInteraction,
} from '../src/discord/commands/cs2.js';
import { parseDust2MatchHtml } from '../src/providers/cs2/cs2SeriesSummary.js';
import { parseValveVrsMarkdown } from '../src/providers/cs2/cs2Standings.js';

const MIGRATIONS_DIR = path.resolve(process.cwd(), 'migrations');
const FIXTURES_DIR = path.resolve(process.cwd(), 'tests', 'fixtures');

function makeInteraction(
  sub: string,
  strings: Record<string, string | null> = {},
  ints: Record<string, number | null> = {}
) {
  const replies: Array<{ content?: string; embeds?: EmbedBuilder[]; files?: AttachmentBuilder[] }> = [];
  const interaction: Cs2CommandInteraction = {
    guildId: 'g1',
    user: { id: 'u1', username: 'Justin' },
    options: {
      getSubcommand: () => sub,
      getString: (name) => strings[name] ?? null,
      getInteger: (name) => ints[name] ?? null,
    },
    deferReply: vi.fn(async () => undefined),
    editReply: vi.fn(async (payload) => {
      replies.push(payload);
    }),
  };
  return { interaction, replies };
}

describe('/cs2 slash commands & Valve Regional Standings (VRS)', () => {
  it('parses Valve VRS Markdown table into ranked teams and 5-player rosters', () => {
    const sampleMd = `### Standings as of 2026_12_07<br />
| Standing | Points | Team Name | Roster | |
| :- | -: | :- | :- | :- |
| 1 | 1959 | MOUZ | PR, Spinx, torzsi, xelex, xertioN | [details](details/1.md) |
| 2 | 1938 | FURIA | FalleN, KSCERATO, molodoy, YEKINDAR, yuurih | [details](details/2.md) |
| 3 | 1762 | Natus Vincere | Aleksib, b1t, iM, makazze, w0nderful | [details](details/3.md) |`;

    const parsed = parseValveVrsMarkdown(sampleMd, 'global');
    expect(parsed.asOfDate).toBe('2026-12-07');
    expect(parsed.rows).toHaveLength(3);
    expect(parsed.rows[0]).toEqual({
      rank: 1,
      points: 1959,
      teamName: 'MOUZ',
      teamCode: 'MOUZ',
      canonicalId: 'mouz',
      roster: ['PR', 'Spinx', 'torzsi', 'xelex', 'xertioN'],
    });
    expect(parsed.rows[2]?.canonicalId).toBe('navi');
    expect(parsed.rows[2]?.teamCode).toBe('NAVI');
  });

  it('handles /cs2 standings, /cs2 schedule, /cs2 last (all maps + map filter + unknown team), and autocomplete', async () => {
    expect(cs2CommandData.name).toBe('cs2');
    const db = await initDatabase({ dbPath: ':memory:', migrationsDir: MIGRATIONS_DIR });
    const subRepo = new SubscriptionRepository(db);
    subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
    const logger = createLogger('silent');
    const now = new Date('2026-12-21T05:00:00Z');

    // Autocomplete
    const acChoices: Array<Array<{ name: string; value: string }>> = [];
    const acInteraction: Cs2AutocompleteInteraction = {
      options: { getFocused: () => ({ name: 'team', value: 'NAVI' }) },
      respond: vi.fn(async (choices) => {
        acChoices.push(choices);
      }),
    };
    await handleCs2Autocomplete(acInteraction, subRepo);
    expect(acChoices[0]?.some((c) => c.value === 'navi')).toBe(true);

    // /cs2 standings (Global & Europe)
    const standingsFetcher = vi.fn(async (region: 'global' | 'europe' | 'americas' | 'asia') => ({
      region,
      asOfDate: '2026-12-07',
      rows: [
        { rank: 1, points: 1959, teamName: 'MOUZ', teamCode: 'MOUZ', canonicalId: 'mouz', roster: [] },
        { rank: 2, points: 1938, teamName: 'FURIA', teamCode: 'FUR', canonicalId: 'furia', roster: [] },
      ],
    }));
    const globalStandings = makeInteraction('standings', { region: 'global' });
    await handleCs2Command(globalStandings.interaction, { subRepo, logger, nowProvider: () => now, standingsFetcher });
    expect(globalStandings.replies[0]?.embeds?.[0]?.toJSON().title).toContain('Global (VRS)');
    expect(globalStandings.replies[0]?.embeds?.[0]?.toJSON().description).toContain('MOUZ');

    const euStandings = makeInteraction('standings', { region: 'europe' });
    await handleCs2Command(euStandings.interaction, { subRepo, logger, nowProvider: () => now, standingsFetcher });
    expect(euStandings.replies[0]?.embeds?.[0]?.toJSON().title).toContain('Europe (VRS)');

    // /cs2 schedule (all & filtered)
    const scheduleFetcher = async () => [
      {
        leagueCode: 'cs2' as const,
        source: 'cs2-dust2',
        externalMatchId: 'dust2:9001',
        dedupKey: 'cs2:furia_vs_navi:83300',
        tournamentName: 'IEM Cologne 2027',
        homeTeamId: 'navi',
        awayTeamId: 'furia',
        homeName: 'Natus Vincere',
        awayName: 'FURIA',
        scheduledStartUtc: '2026-12-25T16:00:00Z',
        status: 'SCHEDULED' as const,
      },
      {
        leagueCode: 'cs2' as const,
        source: 'cs2-dust2',
        externalMatchId: 'dust2:2400796',
        dedupKey: 'cs2:furia_vs_navi:83200',
        tournamentName: 'PGL Major Singapore 2026',
        homeTeamId: 'navi',
        awayTeamId: 'furia',
        homeName: 'Natus Vincere',
        awayName: 'FURIA',
        scheduledStartUtc: '2026-12-13T10:45:00Z',
        status: 'FINAL' as const,
      },
    ];
    const schedAll = makeInteraction('schedule');
    await handleCs2Command(schedAll.interaction, { subRepo, logger, nowProvider: () => now, scheduleFetcher });
    expect(schedAll.replies[0]?.embeds?.[0]?.toJSON().description).toContain('Natus Vincere vs FURIA');

    const schedOther = makeInteraction('schedule', { team: 'mouz' });
    await handleCs2Command(schedOther.interaction, { subRepo, logger, nowProvider: () => now, scheduleFetcher });
    expect(schedOther.replies[0]?.embeds?.[0]?.toJSON().description).toContain('No upcoming scheduled');

    // /cs2 last team:Natus Vincere (4 map PNGs + MVP PNG)
    const fullSeries = parseDust2MatchHtml(
      fs.readFileSync(path.join(FIXTURES_DIR, 'cs2-dust2-navi-furia-2026.html'), 'utf8'),
      'dust2:2400796'
    );
    const lastAll = makeInteraction('last', { team: 'Natus Vincere' });
    await handleCs2Command(lastAll.interaction, {
      subRepo,
      logger,
      nowProvider: () => now,
      scheduleFetcher,
      seriesSummaryFetcher: async () => fullSeries,
    });
    expect(lastAll.replies[0]?.files?.map((f) => f.name)).toEqual([
      'cs2-map-1.png',
      'cs2-map-2.png',
      'cs2-map-3.png',
      'cs2-map-4.png',
      'cs2-series-mvp.png',
    ]);

    // /cs2 last team:Natus Vincere map:3 (ONLY map 3 PNG, NO MVP PNG)
    const lastMap3 = makeInteraction('last', { team: 'Natus Vincere' }, { map: 3 });
    await handleCs2Command(lastMap3.interaction, {
      subRepo,
      logger,
      nowProvider: () => now,
      scheduleFetcher,
      seriesSummaryFetcher: async () => fullSeries,
    });
    expect(lastMap3.replies[0]?.files?.map((f) => f.name)).toEqual(['cs2-map-3.png']);

    // Unknown team
    const unknown = makeInteraction('last', { team: 'NoSuchCs2OrgXYZ' });
    await handleCs2Command(unknown.interaction, { subRepo, logger, nowProvider: () => now, scheduleFetcher });
    expect(unknown.replies[0]?.content).toContain('Could not match CS2 team');

    db.close();
  });
});
