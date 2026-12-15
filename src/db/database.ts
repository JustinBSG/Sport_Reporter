import fs from 'node:fs';
import path from 'node:path';
import Database from 'better-sqlite3';
import type { AppLogger } from '../core/logger.js';

export interface InitDatabaseOptions {
  dbPath: string;
  migrationsDir: string;
  backupsDir?: string;
  logger?: AppLogger;
}

export async function initDatabase(options: InitDatabaseOptions): Promise<Database.Database> {
  const { dbPath, migrationsDir, backupsDir, logger } = options;
  const isFileDb = dbPath !== ':memory:';
  const existedBeforeOpen = isFileDb && fs.existsSync(dbPath) && fs.statSync(dbPath).size > 0;

  if (isFileDb) {
    fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    if (backupsDir) {
      fs.mkdirSync(backupsDir, { recursive: true });
    }
  }

  const db = new Database(dbPath);
  db.pragma('journal_mode = WAL');
  db.pragma('busy_timeout = 5000');
  db.pragma('foreign_keys = ON');

  db.exec(`
    CREATE TABLE IF NOT EXISTS schema_migrations (
      version TEXT PRIMARY KEY,
      applied_at TEXT NOT NULL
    );
  `);

  const migrationFiles = fs
    .readdirSync(migrationsDir)
    .filter((file) => file.endsWith('.sql'))
    .sort();

  const appliedRows = db
    .prepare('SELECT version FROM schema_migrations')
    .all() as Array<{ version: string }>;
  const applied = new Set(appliedRows.map((row) => row.version));
  const pending = migrationFiles.filter((file) => !applied.has(file));

  if (pending.length > 0 && existedBeforeOpen && backupsDir) {
    const nextVersion = pending[0]?.replace(/\.sql$/, '') ?? 'unknown';
    const backupFile = path.join(backupsDir, `pre_migration_${nextVersion}_${Date.now()}.db`);
    await db.backup(backupFile);
    logger?.info({ backupFile, pendingCount: pending.length }, 'Created pre-migration SQLite backup');
  }

  const insertMigration = db.prepare(
    'INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (?, ?)'
  );

  for (const file of pending) {
    const sql = fs.readFileSync(path.join(migrationsDir, file), 'utf8');
    const applyOne = db.transaction(() => {
      db.exec(sql);
      insertMigration.run(file, new Date().toISOString());
    });
    applyOne();
    logger?.info({ migration: file }, 'Applied database migration');
  }

  return db;
}
