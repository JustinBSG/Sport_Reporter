import path from 'node:path';
import { z } from 'zod';

export const DEFAULT_LOL_ESPORTS_API_KEY =
  '0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z';

const optionalNonEmpty = z
  .string()
  .optional()
  .transform((val) => {
    const trimmed = val?.trim();
    return trimmed && trimmed.length > 0 ? trimmed : undefined;
  });

const envSchema = z.object({
  NODE_ENV: optionalNonEmpty,
  DISCORD_BOT_TOKEN: z.string().trim().min(1, 'DISCORD_BOT_TOKEN is required'),
  DISCORD_CLIENT_ID: z.string().trim().min(1, 'DISCORD_CLIENT_ID is required'),
  DISCORD_GUILD_ID: z.string().trim().min(1, 'DISCORD_GUILD_ID is required'),
  OWNER_DISCORD_ID: optionalNonEmpty,
  DATA_DIR: optionalNonEmpty,
  RAILWAY_VOLUME_MOUNT_PATH: optionalNonEmpty,
  LOL_ESPORTS_API_KEY: optionalNonEmpty,
  VALORANT_ESPORTS_API_KEY: optionalNonEmpty,
  LEAGUEPEDIA_BOT_USER: optionalNonEmpty,
  LEAGUEPEDIA_BOT_PASS: optionalNonEmpty,
  LOG_LEVEL: z
    .enum(['fatal', 'error', 'warn', 'info', 'debug', 'trace'])
    .default('info'),
});

export interface AppConfig {
  nodeEnv: string;
  discordBotToken: string;
  discordClientId: string;
  discordGuildId: string;
  ownerDiscordId: string | undefined;
  dataDir: string;
  dbPath: string;
  backupsDir: string;
  railwayVolumeMountPath: string | undefined;
  dataDirWarning: string | undefined;
  lolEsportsApiKey: string;
  valorantEsportsApiKey: string;
  leaguepediaBotUser: string | undefined;
  leaguepediaBotPass: string | undefined;
  logLevel: 'fatal' | 'error' | 'warn' | 'info' | 'debug' | 'trace';
}

export function loadEnv(source: Record<string, string | undefined> = process.env): AppConfig {
  const parsed = envSchema.safeParse(source);
  if (!parsed.success) {
    const details = parsed.error.issues
      .map((issue) => `${issue.path.join('.') || 'env'}: ${issue.message}`)
      .join('; ');
    throw new Error(
      `Invalid environment configuration (${details}). Copy .env.example to .env and fill in the required values.`
    );
  }

  const nodeEnv = parsed.data.NODE_ENV ?? 'development';
  const railwayVolumeMountPath = parsed.data.RAILWAY_VOLUME_MOUNT_PATH;
  const configuredDataDir = parsed.data.DATA_DIR;
  let dataDir: string;
  let dataDirWarning: string | undefined;

  if (railwayVolumeMountPath) {
    const volumeRoot = path.resolve(railwayVolumeMountPath);
    if (!configuredDataDir) {
      dataDir = volumeRoot;
    } else {
      const candidate = path.resolve(configuredDataDir);
      const volumePrefix = volumeRoot.endsWith(path.sep)
        ? volumeRoot
        : `${volumeRoot}${path.sep}`;
      const isInsideVolume = candidate === volumeRoot || candidate.startsWith(volumePrefix);
      if (isInsideVolume) {
        dataDir = candidate;
      } else {
        dataDir = volumeRoot;
        dataDirWarning = `DATA_DIR (${configuredDataDir} -> ${candidate}) points outside RAILWAY_VOLUME_MOUNT_PATH (${volumeRoot}); using persistent volume ${volumeRoot} instead to prevent data loss on redeploy`;
      }
    }
  } else {
    const defaultDataDir = nodeEnv === 'production' ? '/data' : './data';
    dataDir = path.resolve(configuredDataDir ?? defaultDataDir);
  }

  return {
    nodeEnv,
    discordBotToken: parsed.data.DISCORD_BOT_TOKEN,
    discordClientId: parsed.data.DISCORD_CLIENT_ID,
    discordGuildId: parsed.data.DISCORD_GUILD_ID,
    ownerDiscordId: parsed.data.OWNER_DISCORD_ID,
    dataDir,
    dbPath: path.join(dataDir, 'sport_reporter.db'),
    backupsDir: path.join(dataDir, 'backups'),
    railwayVolumeMountPath,
    dataDirWarning,
    lolEsportsApiKey: parsed.data.LOL_ESPORTS_API_KEY ?? DEFAULT_LOL_ESPORTS_API_KEY,
    valorantEsportsApiKey:
      parsed.data.VALORANT_ESPORTS_API_KEY ??
      parsed.data.LOL_ESPORTS_API_KEY ??
      DEFAULT_LOL_ESPORTS_API_KEY,
    leaguepediaBotUser: parsed.data.LEAGUEPEDIA_BOT_USER,
    leaguepediaBotPass: parsed.data.LEAGUEPEDIA_BOT_PASS,
    logLevel: parsed.data.LOG_LEVEL,
  };
}
