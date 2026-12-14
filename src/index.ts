import 'dotenv/config';
import { pathToFileURL } from 'node:url';
import Database from 'better-sqlite3';
import { version as discordJsVersion } from 'discord.js';
import pino from 'pino';
import { z } from 'zod';

const greetingSchema = z.object({
  message: z.string().min(1),
  discordJsVersion: z.string().min(1),
  sqliteVersion: z.string().min(1),
});

export type HelloWorldPayload = z.infer<typeof greetingSchema>;

export function getHelloWorld(): HelloWorldPayload {
  const db = new Database(':memory:');
  try {
    const row = db.prepare('SELECT sqlite_version() AS version').get() as { version: string };
    return greetingSchema.parse({
      message: 'Hello World from Sport Reporter!',
      discordJsVersion,
      sqliteVersion: row.version,
    });
  } finally {
    db.close();
  }
}

export function main(): void {
  const logger = pino({
    level: process.env.LOG_LEVEL ?? 'info',
  });

  const payload = getHelloWorld();
  logger.info(payload, payload.message);
}

const isDirectRun =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isDirectRun) {
  main();
}
