import 'dotenv/config';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { loadEnv } from './config/env.js';
import { HealthWatchdog } from './core/healthWatchdog.js';
import { createLogger } from './core/logger.js';
import { runEplNewsDigest, runEplTransferWatch } from './core/eplNewsDigest.js';
import { runLolNewsDigest, runLolTradeWatch } from './core/lolNewsDigest.js';
import { runValorantNewsDigest, runValorantRosterWatch } from './core/valorantNewsDigest.js';
import { runCs2NewsDigest, runCs2RosterWatch } from './core/cs2NewsDigest.js';
import { MatchEvaluator } from './core/matchEvaluator.js';
import { runNbaNewsDigest, runNbaTradeWatch } from './core/nbaNewsDigest.js';
import { AdaptiveScheduler } from './core/scheduler.js';
import { shutdownSvgWorker } from './core/svgRenderer.js';
import { DEFAULT_TEAM_CATALOG } from './data/seedCatalog.js';
import { runDailyBackup } from './db/backup.js';
import { initDatabase } from './db/database.js';
import { HealthRepository } from './db/health.js';
import { MatchRepository } from './db/matches.js';
import { NewsRepository } from './db/news.js';
import { SettingsRepository } from './db/repositories.js';
import { SubscriptionRepository } from './db/subscriptions.js';
import { createDiscordBot } from './discord/client.js';
import type { NewsCheckExecutor, NewsCheckLeagueOutcome } from './discord/commands/news.js';
import { LEAGUE_CODES, type LeagueCode } from './domain/types.js';
import { createEspnEplProvider, createEspnNbaProvider } from './providers/espn/espnProvider.js';
import { fetchEplMatchSummary } from './providers/espn/eplSummary.js';
import { fetchNbaGameSummary } from './providers/espn/nbaSummary.js';
import { createLolLeaguepediaProvider } from './providers/lol/leaguepediaProvider.js';
import { createLolHybridProvider } from './providers/lol/lolHybridProvider.js';
import { fetchLolSeriesSummary } from './providers/lol/lolSeriesSummary.js';
import { createLolRiotProvider } from './providers/lol/riotProvider.js';
import { createValorantRiotProvider } from './providers/valorant/riotProvider.js';
import { createValorantHybridProvider } from './providers/valorant/valorantHybridProvider.js';
import { fetchValorantSeriesSummary } from './providers/valorant/valorantSeriesSummary.js';
import { createVlrProvider } from './providers/valorant/vlrProvider.js';
import { createCs2HybridProvider } from './providers/cs2/cs2HybridProvider.js';
import { fetchCs2SeriesSummary } from './providers/cs2/cs2SeriesSummary.js';
import { createDust2Provider } from './providers/cs2/dust2Provider.js';
import { fetchValveVrsRosterForTeam } from './providers/cs2/cs2Standings.js';
import { createLiquipediaCs2Provider } from './providers/cs2/liquipediaProvider.js';

export async function main(): Promise<void> {
  const config = loadEnv();
  const logger = createLogger(config.logLevel);

  const currentDir = path.dirname(fileURLToPath(import.meta.url));
  const migrationsDir = path.resolve(currentDir, '..', 'migrations');

  if (config.dataDirWarning) {
    logger.warn(
      {
        dataDir: config.dataDir,
        dbPath: config.dbPath,
        railwayVolumeMountPath: config.railwayVolumeMountPath,
      },
      config.dataDirWarning
    );
  }

  const db = await initDatabase({
    dbPath: config.dbPath,
    migrationsDir,
    backupsDir: config.backupsDir,
    logger,
  });

  const repo = new SettingsRepository(db);
  const subRepo = new SubscriptionRepository(db);
  const matchRepo = new MatchRepository(db);
  const healthRepo = new HealthRepository(db);
  const newsRepo = new NewsRepository(db);
  const startedAtMs = Date.now();
  const persistedSubscriptions = subRepo.listSubscriptions(config.discordGuildId).length;
  logger.info(
    {
      dataDir: config.dataDir,
      dbPath: config.dbPath,
      railwayVolumeMountPath: config.railwayVolumeMountPath ?? null,
      persistedSubscriptions,
    },
    'Initialized SQLite storage'
  );
  const seededCount = subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
  logger.info({ seededCount }, 'Synced default team catalog');

  const schedulerRef: { current?: AdaptiveScheduler } = {};
  const newsCheckRef: { current?: NewsCheckExecutor } = {};

  const bot = createDiscordBot({
    config,
    db,
    repo,
    subRepo,
    healthRepo,
    matchRepo,
    startedAtMs,
    getPollingMode: () => schedulerRef.current?.getPollingMode() ?? 'normal',
    executeNewsCheck: (guildId, kind, leagues) => {
      if (!newsCheckRef.current) {
        throw new Error('News check runner is not initialized');
      }
      return newsCheckRef.current(guildId, kind, leagues);
    },
    logger,
    onReady: () => {
      schedulerRef.current?.start();
    },
  });

  const lolProvider = createLolHybridProvider({
    riotProvider: createLolRiotProvider({ apiKey: config.lolEsportsApiKey }),
    leaguepediaProvider: createLolLeaguepediaProvider({
      botUser: config.leaguepediaBotUser,
      botPass: config.leaguepediaBotPass,
      logger,
    }),
    logger,
  });

  const valorantProvider = createValorantHybridProvider({
    riotProvider: createValorantRiotProvider({ apiKey: config.valorantEsportsApiKey }),
    vlrProvider: createVlrProvider(),
    logger,
  });

  const cs2Provider = createCs2HybridProvider({
    dust2Provider: createDust2Provider({
      rosterFallback: (teamNameOrId) => fetchValveVrsRosterForTeam(teamNameOrId),
    }),
    liquipediaProvider: createLiquipediaCs2Provider(),
    logger,
  });

  const watchdog = new HealthWatchdog({
    guildId: config.discordGuildId,
    ownerDiscordId: config.ownerDiscordId,
    healthRepo,
    settingsRepo: repo,
    dispatcher: bot,
    logger,
  });

  const evaluator = new MatchEvaluator(matchRepo, repo, bot, logger, {
    nbaSummaryFetcher: (eventId) => fetchNbaGameSummary(eventId, undefined, { forLivingCard: true }),
    eplSummaryFetcher: (eventId, competitionSlug) =>
      fetchEplMatchSummary(eventId, { competitionSlug, forLivingCard: true }),
    lolSeriesSummaryFetcher: (match, isNewGame) =>
      fetchLolSeriesSummary({
        matchId: match.externalMatchId,
        forLivingCard: true,
        teamAId: match.homeTeamId,
        teamBId: match.awayTeamId,
        scheduledStartUtc: match.scheduledStartUtc,
        riotApiKey: config.lolEsportsApiKey,
      }, isNewGame),
    valorantSeriesSummaryFetcher: (match) =>
      fetchValorantSeriesSummary({
        matchId: match.externalMatchId,
        forLivingCard: true,
        teamAId: match.homeTeamId,
        teamBId: match.awayTeamId,
        teamAName: match.homeName,
        teamBName: match.awayName,
        tournamentName: match.tournamentName,
        scheduledStartUtc: match.scheduledStartUtc,
        riotApiKey: config.valorantEsportsApiKey,
      }),
    cs2SeriesSummaryFetcher: (match) =>
      fetchCs2SeriesSummary({
        matchId: match.externalMatchId,
        teamAId: match.homeTeamId,
        teamBId: match.awayTeamId,
        teamAName: match.homeName,
        teamBName: match.awayName,
        tournamentName: match.tournamentName,
        scheduledStartUtc: match.scheduledStartUtc,
      }).catch(() => null),
  });
  function newsDeps(now: Date) {
    return {
      guildId: config.discordGuildId,
      subRepo,
      matchRepo,
      settingsRepo: repo,
      newsRepo,
      dispatcher: bot,
      logger,
      watchdog,
      nowProvider: () => now,
    };
  }

  async function runNewsTasks(tasks: Promise<unknown>[], message: string) {
    for (const result of await Promise.allSettled(tasks)) {
      if (result.status === 'rejected') logger.error({ err: result.reason }, message);
    }
  }

  const digestRunners: Record<
    LeagueCode,
    (deps: ReturnType<typeof newsDeps>) => Promise<{ sent: boolean; channelId: string | null; itemCount: number }>
  > = {
    nba: runNbaNewsDigest,
    epl: runEplNewsDigest,
    lol: runLolNewsDigest,
    valorant: runValorantNewsDigest,
    cs2: runCs2NewsDigest,
  };
  const tradeWatchRunners: Record<
    LeagueCode,
    (deps: ReturnType<typeof newsDeps>) => Promise<{ sent: boolean; channelId: string | null; itemCount: number }>
  > = {
    nba: runNbaTradeWatch,
    epl: runEplTransferWatch,
    lol: runLolTradeWatch,
    valorant: runValorantRosterWatch,
    cs2: runCs2RosterWatch,
  };

  newsCheckRef.current = (guildId, kind, leagues) => {
    const run = async (): Promise<NewsCheckLeagueOutcome[]> => {
      const deps = { ...newsDeps(new Date()), guildId };
      const runners = kind === 'trades' ? tradeWatchRunners : digestRunners;
      const trackedCounts = leagues.map(
        (league) => subRepo.listSubscriptions(guildId, league).length
      );
      const settled = await Promise.allSettled(leagues.map((league) => runners[league](deps)));
      return leagues.map((league, idx) => {
        const result = settled[idx]!;
        const trackedTeams = trackedCounts[idx]!;
        if (result.status === 'fulfilled') {
          return {
            league,
            trackedTeams,
            sent: result.value.sent,
            channelId: result.value.channelId,
            itemCount: result.value.itemCount,
          };
        }
        const err = result.reason;
        const message = err instanceof Error ? err.message : String(err);
        logger.error(
          { err, guildId, league, kind, operation: 'manual_news_check', status: 'failed' },
          'Manual news check failed for league'
        );
        return {
          league,
          trackedTeams,
          sent: false,
          channelId: null,
          itemCount: 0,
          error: message,
        };
      });
    };
    return schedulerRef.current ? schedulerRef.current.runExclusiveNewsTask(run) : run();
  };

  const scheduler = new AdaptiveScheduler({
    guildId: config.discordGuildId,
    providers: [createEspnNbaProvider(), createEspnEplProvider(), lolProvider, valorantProvider, cs2Provider],
    evaluator,
    watchdog,
    onDailyBackup: async () => {
      await runDailyBackup(db, config.backupsDir, { logger });
    },
    onNewsDigest: (now) => {
      const deps = newsDeps(now);
      return runNewsTasks(
        LEAGUE_CODES.map((league) => digestRunners[league](deps)),
        'News digest task failed'
      );
    },
    onHourlyTradeWatch: (now) => {
      const deps = newsDeps(now);
      return runNewsTasks(
        LEAGUE_CODES.map((league) => tradeWatchRunners[league](deps)),
        'Hourly confirmed trade watch task failed'
      );
    },
    logger,
  });
  schedulerRef.current = scheduler;

  let shuttingDown = false;
  const shutdown = async (signal: string): Promise<void> => {
    if (shuttingDown) {
      return;
    }
    shuttingDown = true;
    logger.info({ signal }, 'Shutting down Sport Reporter');
    scheduler.stop();
    await bot.stop();
    await shutdownSvgWorker();
    try {
      db.pragma('wal_checkpoint(TRUNCATE)');
    } catch (err) {
      logger.warn({ err }, 'Failed SQLite WAL checkpoint during shutdown');
    }
    db.close();
    process.exit(0);
  };

  process.once('SIGINT', () => {
    void shutdown('SIGINT');
  });
  process.once('SIGTERM', () => {
    void shutdown('SIGTERM');
  });

  await bot.start();
}

const isDirectRun =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isDirectRun) {
  main().catch((err: unknown) => {
    const logger = createLogger(process.env.LOG_LEVEL ?? 'info');
    logger.fatal({ err }, 'Fatal error during Sport Reporter startup');
    process.exit(1);
  });
}
