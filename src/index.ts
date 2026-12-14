import 'dotenv/config';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { loadEnv } from './config/env.js';
import { createLogger } from './core/logger.js';
import { DEFAULT_TEAM_CATALOG } from './data/seedCatalog.js';
import { initDatabase } from './db/database.js';
import { SettingsRepository } from './db/repositories.js';
import { SubscriptionRepository } from './db/subscriptions.js';
import { createDiscordBot } from './discord/client.js';

export async function main(): Promise<void> {
  const config = loadEnv();
  const logger = createLogger(config.logLevel);

  const currentDir = path.dirname(fileURLToPath(import.meta.url));
  const migrationsDir = path.resolve(currentDir, '..', 'migrations');

  const db = await initDatabase({
    dbPath: config.dbPath,
    migrationsDir,
    backupsDir: config.backupsDir,
    logger,
  });

  const repo = new SettingsRepository(db);
  const subRepo = new SubscriptionRepository(db);
  const seededCount = subRepo.seedTeamCatalog(DEFAULT_TEAM_CATALOG);
  logger.info({ seededCount }, 'Synced default team catalog');

  const bot = createDiscordBot({ config, repo, subRepo, logger });

  let shuttingDown = false;
  const shutdown = async (signal: string): Promise<void> => {
    if (shuttingDown) {
      return;
    }
    shuttingDown = true;
    logger.info({ signal }, 'Shutting down Sport Reporter');
    await bot.stop();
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
