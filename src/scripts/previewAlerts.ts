import 'dotenv/config';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { REST, Routes, type EmbedBuilder } from 'discord.js';
import { loadEnv } from '../config/env.js';
import {
  assertNoSpoilerLeak,
  formatFinalResultEmbed,
  formatPreGameEmbed,
} from '../core/spoilerFormatter.js';
import { initDatabase } from '../db/database.js';
import { SettingsRepository } from '../db/repositories.js';
import type { LeagueCode, TrackedMatchRecord } from '../domain/types.js';
import { createEspnEplProvider, createEspnNbaProvider } from '../providers/espn/espnProvider.js';
import { createLolRiotProvider } from '../providers/lol/riotProvider.js';

function readFixture(fileName: string): unknown {
  const filePath = path.resolve(process.cwd(), 'tests', 'fixtures', fileName);
  return JSON.parse(fs.readFileSync(filePath, 'utf8')) as unknown;
}

export function parsePreviewArgs(argv: string[]): { league: LeagueCode; dryRun: boolean } {
  const leagueIdx = argv.indexOf('--league');
  const positionalLeague = argv.find((arg) => arg === 'nba' || arg === 'epl' || arg === 'lol');
  const rawLeague = leagueIdx >= 0 ? argv[leagueIdx + 1] : (positionalLeague ?? 'nba');
  const league: LeagueCode = rawLeague === 'epl' || rawLeague === 'lol' ? rawLeague : 'nba';
  const dryRun = argv.includes('--dry-run') || argv.includes('dry-run');
  return { league, dryRun };
}

export async function buildSampleEmbeds(league: LeagueCode) {
  let provider;
  if (league === 'lol') {
    const leagues = readFixture('lol-riot-leagues.json');
    const schedule = readFixture('lol-riot-schedule.json');
    const teamsMap = readFixture('lol-riot-teams.json') as Record<string, unknown>;
    provider = createLolRiotProvider({
      fetcher: async (url: string) => {
        if (url.includes('getLeagues')) return leagues;
        if (url.includes('getTeams') && url.includes('id=t1')) return teamsMap['t1'];
        if (url.includes('getTeams') && url.includes('id=gen-g')) return teamsMap['gen-g'];
        if (url.includes('leagueId=98767991310872058')) return schedule;
        return { data: { schedule: { events: [] } } };
      },
      nowProvider: () => new Date('2026-12-15T00:00:00Z'),
    });
  } else {
    const scoreboardFile =
      league === 'nba' ? 'espn-nba-scoreboard.json' : 'espn-epl-scoreboard.json';
    const summaryFile = league === 'nba' ? 'espn-nba-summary.json' : 'espn-epl-summary.json';

    const scoreboard = readFixture(scoreboardFile);
    const summary = readFixture(summaryFile);
    const fetcher = async (url: string) => (url.includes('summary') ? summary : scoreboard);
    const nowFn = () => new Date('2026-12-15T00:00:00Z');
    provider =
      league === 'nba'
        ? createEspnNbaProvider(fetcher, nowFn)
        : createEspnEplProvider(fetcher, nowFn);
  }

  const matches = await provider.fetchSchedule(1);
  const scheduled = matches.find((m) => m.status === 'SCHEDULED') ?? matches[0];
  const finished = matches.find((m) => m.status === 'FINAL' && m.result);

  if (!scheduled || !finished || !finished.result) {
    throw new Error(`${league.toUpperCase()} preview fixtures missing scheduled or final match`);
  }

  const tracked: TrackedMatchRecord = {
    id: 1,
    leagueCode: scheduled.leagueCode,
    source: scheduled.source,
    externalMatchId: scheduled.externalMatchId,
    dedupKey: scheduled.dedupKey,
    tournamentName: scheduled.tournamentName,
    homeTeamId: scheduled.homeTeamId,
    awayTeamId: scheduled.awayTeamId,
    homeName: scheduled.homeName,
    awayName: scheduled.awayName,
    scheduledStartUtc: scheduled.scheduledStartUtc,
    status: 'SCHEDULED',
    finalConfirmCount: 0,
    lastPayloadJson: '{}',
    updatedAt: new Date().toISOString(),
  };

  const roster = await provider.fetchPreGameRoster(tracked);
  const preGameEmbed = formatPreGameEmbed(scheduled, roster);
  const finalEmbed = formatFinalResultEmbed(finished, finished.result);
  assertNoSpoilerLeak(finalEmbed);

  return { preGameEmbed, finalEmbed };
}

export interface RestPoster {
  post(fullRoute: `/${string}`, options: { body: unknown }): Promise<unknown>;
}

export async function sendPreviewEmbeds(
  rest: RestPoster,
  channelId: string,
  preGameEmbed: EmbedBuilder,
  finalEmbed: EmbedBuilder
): Promise<void> {
  const route = Routes.channelMessages(channelId);
  await rest.post(route, { body: { embeds: [preGameEmbed.toJSON()] } });
  await rest.post(route, { body: { embeds: [finalEmbed.toJSON()] } });
}

async function run(): Promise<void> {
  const { league, dryRun } = parsePreviewArgs(process.argv.slice(2));
  const { preGameEmbed, finalEmbed } = await buildSampleEmbeds(league);

  process.stdout.write(
    `${JSON.stringify(
      {
        league,
        preGamePreview: preGameEmbed.toJSON(),
        finalResultPreview: finalEmbed.toJSON(),
      },
      null,
      2
    )}\n`
  );

  if (dryRun) {
    process.stdout.write('Dry run only — skipped posting to Discord.\n');
    return;
  }

  const config = loadEnv();
  const migrationsDir = path.resolve(process.cwd(), 'migrations');
  const db = await initDatabase({
    dbPath: config.dbPath,
    migrationsDir,
    backupsDir: config.backupsDir,
  });

  try {
    const repo = new SettingsRepository(db);
    const channelId = repo.resolveChannelForLeague(config.discordGuildId, league);
    if (!channelId) {
      throw new Error(
        `No target Discord channel configured for ${league}. Start the bot or run /channel set first.`
      );
    }

    const rest = new REST({ version: '10' }).setToken(config.discordBotToken);
    await sendPreviewEmbeds(rest, channelId, preGameEmbed, finalEmbed);
    process.stdout.write(
      `Sent ${league.toUpperCase()} preview cards to Discord channel ${channelId}.\n`
    );
  } finally {
    db.close();
  }
}

const isDirectRun =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isDirectRun) {
  run().catch((err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    process.stderr.write(`Preview error: ${msg}\n`);
    process.exit(1);
  });
}
