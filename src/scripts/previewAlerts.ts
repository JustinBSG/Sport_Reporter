import 'dotenv/config';
import fs from 'node:fs';
import path from 'node:path';
import { Client, GatewayIntentBits } from 'discord.js';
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

function readFixture(fileName: string): unknown {
  const filePath = path.resolve(process.cwd(), 'tests', 'fixtures', fileName);
  return JSON.parse(fs.readFileSync(filePath, 'utf8')) as unknown;
}

function parseArgs(argv: string[]): { league: LeagueCode; send: boolean } {
  const leagueIdx = argv.indexOf('--league');
  const positionalLeague = argv.find((arg) => arg === 'nba' || arg === 'epl' || arg === 'lol');
  const rawLeague = leagueIdx >= 0 ? argv[leagueIdx + 1] : positionalLeague ?? 'nba';
  const league: LeagueCode = rawLeague === 'epl' || rawLeague === 'lol' ? rawLeague : 'nba';
  const send = argv.includes('--send') || argv.includes('send');
  return { league, send };
}

async function buildSampleEmbeds(league: LeagueCode) {
  if (league !== 'nba' && league !== 'epl') {
    throw new Error(`Preview fixtures for league '${league}' are not wired yet.`);
  }

  const scoreboardFile =
    league === 'nba' ? 'espn-nba-scoreboard.json' : 'espn-epl-scoreboard.json';
  const summaryFile = league === 'nba' ? 'espn-nba-summary.json' : 'espn-epl-summary.json';

  const scoreboard = readFixture(scoreboardFile);
  const summary = readFixture(summaryFile);
  const fetcher = async (url: string) => (url.includes('summary') ? summary : scoreboard);
  const nowFn = () => new Date('2026-12-15T00:00:00Z');
  const provider =
    league === 'nba'
      ? createEspnNbaProvider(fetcher, nowFn)
      : createEspnEplProvider(fetcher, nowFn);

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

async function run(): Promise<void> {
  const { league, send } = parseArgs(process.argv.slice(2));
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

  if (!send) {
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

    const client = new Client({ intents: [GatewayIntentBits.Guilds] });
    await client.login(config.discordBotToken);
    try {
      const channel = await client.channels.fetch(channelId);
      if (!channel || !channel.isSendable()) {
        throw new Error(`Channel ${channelId} is missing or not sendable.`);
      }
      await channel.send({ embeds: [preGameEmbed] });
      await channel.send({ embeds: [finalEmbed] });
      process.stdout.write(`Sent ${league.toUpperCase()} preview cards to channel ${channelId}.\n`);
    } finally {
      client.destroy();
    }
  } finally {
    db.close();
  }
}

run().catch((err: unknown) => {
  const msg = err instanceof Error ? err.message : String(err);
  process.stderr.write(`Preview error: ${msg}\n`);
  process.exit(1);
});
