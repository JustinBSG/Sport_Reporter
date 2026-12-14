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
import { createLolLeaguepediaProvider } from '../providers/lol/leaguepediaProvider.js';
import { createLolRiotProvider } from '../providers/lol/riotProvider.js';

export type PreviewTarget = 'nba' | 'epl' | 'lol' | 'worlds' | 'ewc';

function readFixture(fileName: string): unknown {
  const filePath = path.resolve(process.cwd(), 'tests', 'fixtures', fileName);
  return JSON.parse(fs.readFileSync(filePath, 'utf8')) as unknown;
}

function isPreviewTarget(value: string | undefined): value is PreviewTarget {
  return (
    value === 'nba' ||
    value === 'epl' ||
    value === 'lol' ||
    value === 'worlds' ||
    value === 'ewc'
  );
}

export function parsePreviewArgs(argv: string[]): {
  target: PreviewTarget;
  league: LeagueCode;
  dryRun: boolean;
} {
  const leagueIdx = argv.indexOf('--league');
  const positional = argv.find((arg) => isPreviewTarget(arg));
  const rawTarget = leagueIdx >= 0 ? argv[leagueIdx + 1] : (positional ?? 'nba');
  const target: PreviewTarget = isPreviewTarget(rawTarget) ? rawTarget : 'nba';
  const league: LeagueCode = target === 'worlds' || target === 'ewc' ? 'lol' : target;
  const dryRun = argv.includes('--dry-run') || argv.includes('dry-run');
  return { target, league, dryRun };
}

export async function buildSampleEmbeds(target: PreviewTarget) {
  let provider;
  let nowDate = new Date('2026-12-15T00:00:00Z');
  let targetLeagueId = '98767991310872058';

  if (target === 'ewc') {
    const matchFixture = readFixture('lol-leaguepedia-matches.json');
    const rosterFixture = readFixture('lol-leaguepedia-rosters.json');
    const ewcProvider = createLolLeaguepediaProvider({
      fetcher: async (url: string) =>
        url.includes('TournamentRosters') ? rosterFixture : matchFixture,
      minIntervalMs: 0,
      nowProvider: () => nowDate,
    });

    const matches = (await ewcProvider.fetchSchedule(3)).filter((m) =>
      m.tournamentName.includes('Esports World Cup 2026')
    );
    const scheduled = matches.find((m) => m.status === 'SCHEDULED');
    const finished = matches.find((m) => m.status === 'FINAL' && m.result);

    if (!scheduled || !finished || !finished.result) {
      throw new Error('EWC preview fixtures missing scheduled or final match');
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

    const roster = await ewcProvider.fetchPreGameRoster(tracked);
    const preGameEmbed = formatPreGameEmbed(scheduled, roster);
    const finalEmbed = formatFinalResultEmbed(finished, finished.result);
    assertNoSpoilerLeak(finalEmbed);
    return { preGameEmbed, finalEmbed };
  }

  if (target === 'worlds') {
    const leagues = readFixture('lol-riot-leagues.json');
    const worldsSchedule = readFixture('lol-worlds-semifinals.json');
    const teamsMap = readFixture('lol-riot-teams.json') as Record<string, unknown>;
    nowDate = new Date('2026-10-31T00:00:00Z');
    targetLeagueId = '98767975604431411';

    const worldsProvider = createLolRiotProvider({
      fetcher: async (url: string) => {
        if (url.includes('getLeagues')) return leagues;
        if (url.includes('getTeams') && url.includes('id=t1')) return teamsMap['t1'];
        if (url.includes('getTeams') && url.includes('id=bilibili-gaming')) {
          return teamsMap['bilibili-gaming'];
        }
        if (url.includes(`leagueId=${targetLeagueId}`)) return worldsSchedule;
        return { data: { schedule: { events: [] } } };
      },
      nowProvider: () => nowDate,
    });

    // Worlds fixture deliberately holds two same-day snapshots (unstarted + completed) for BLG vs T1
    const rawSchedule = worldsSchedule as {
      data: {
        schedule: {
          events: Array<{ state: string }>;
        };
      };
    };
    const scheduledOnly = {
      data: {
        schedule: {
          events: rawSchedule.data.schedule.events.filter((e) => e.state === 'unstarted'),
        },
      },
    };
    const finalOnly = {
      data: {
        schedule: {
          events: rawSchedule.data.schedule.events.filter((e) => e.state === 'completed'),
        },
      },
    };

    const scheduledProvider = createLolRiotProvider({
      fetcher: async (url: string) => {
        if (url.includes('getLeagues')) return leagues;
        if (url.includes('getTeams') && url.includes('id=t1')) return teamsMap['t1'];
        if (url.includes('getTeams') && url.includes('id=bilibili-gaming')) {
          return teamsMap['bilibili-gaming'];
        }
        if (url.includes(`leagueId=${targetLeagueId}`)) return scheduledOnly;
        return { data: { schedule: { events: [] } } };
      },
      nowProvider: () => nowDate,
    });

    const scheduled = (await scheduledProvider.fetchSchedule(1))[0];
    const finalProvider = createLolRiotProvider({
      fetcher: async (url: string) => {
        if (url.includes('getLeagues')) return leagues;
        if (url.includes(`leagueId=${targetLeagueId}`)) return finalOnly;
        return { data: { schedule: { events: [] } } };
      },
      nowProvider: () => nowDate,
    });
    const finished = (await finalProvider.fetchSchedule(1))[0];

    if (!scheduled || !finished || !finished.result) {
      throw new Error('Worlds preview fixtures missing scheduled or final match');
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

    const roster = await worldsProvider.fetchPreGameRoster(tracked);
    const preGameEmbed = formatPreGameEmbed(scheduled, roster);
    const finalEmbed = formatFinalResultEmbed(finished, finished.result);
    assertNoSpoilerLeak(finalEmbed);
    return { preGameEmbed, finalEmbed };
  }

  if (target === 'lol') {
    const leagues = readFixture('lol-riot-leagues.json');
    const schedule = readFixture('lol-riot-schedule.json');
    const teamsMap = readFixture('lol-riot-teams.json') as Record<string, unknown>;
    provider = createLolRiotProvider({
      fetcher: async (url: string) => {
        if (url.includes('getLeagues')) return leagues;
        if (url.includes('getTeams') && url.includes('id=t1')) return teamsMap['t1'];
        if (url.includes('getTeams') && url.includes('id=gen-g')) return teamsMap['gen-g'];
        if (url.includes(`leagueId=${targetLeagueId}`)) return schedule;
        return { data: { schedule: { events: [] } } };
      },
      nowProvider: () => nowDate,
    });
  } else {
    const scoreboardFile =
      target === 'nba' ? 'espn-nba-scoreboard.json' : 'espn-epl-scoreboard.json';
    const summaryFile = target === 'nba' ? 'espn-nba-summary.json' : 'espn-epl-summary.json';

    const scoreboard = readFixture(scoreboardFile);
    const summary = readFixture(summaryFile);
    const fetcher = async (url: string) => (url.includes('summary') ? summary : scoreboard);
    const nowFn = () => nowDate;
    provider =
      target === 'nba'
        ? createEspnNbaProvider(fetcher, nowFn)
        : createEspnEplProvider(fetcher, nowFn);
  }

  const matches = await provider.fetchSchedule(1);
  const scheduled = matches.find((m) => m.status === 'SCHEDULED') ?? matches[0];
  const finished = matches.find((m) => m.status === 'FINAL' && m.result);

  if (!scheduled || !finished || !finished.result) {
    throw new Error(`${target.toUpperCase()} preview fixtures missing scheduled or final match`);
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
  const { target, league, dryRun } = parsePreviewArgs(process.argv.slice(2));
  const { preGameEmbed, finalEmbed } = await buildSampleEmbeds(target);

  process.stdout.write(
    `${JSON.stringify(
      {
        target,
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
      `Sent ${target.toUpperCase()} preview cards to Discord channel ${channelId}.\n`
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
