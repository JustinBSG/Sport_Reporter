import type Database from 'better-sqlite3';
import { SEEN_NEWS_RETENTION_DAYS } from '../core/newsDedup.js';

export type NewsCategory =
  | 'transaction'
  | 'shams_trade'
  | 'team_news'
  | 'referee_l2m'
  | 'lol_news'
  | 'lol_trade'
  | 'epl_news'
  | 'epl_transfer'
  | 'valorant_news'
  | 'valorant_roster'
  | 'cs2_news'
  | 'cs2_roster';

export type NewsStreamKey =
  | 'nba:digest'
  | 'lol:digest'
  | 'epl:digest'
  | 'valorant:digest'
  | 'cs2:digest'
  | 'nba:trade_watch'
  | 'lol:trade_watch'
  | 'epl:transfer_watch'
  | 'valorant:roster_watch'
  | 'cs2:roster_watch';

export interface NewsReportState {
  guildId: string;
  streamKey: NewsStreamKey;
  lastCheckedAt: string;
  lastReportedAt: string | null;
}

interface NewsReportStateRow {
  guild_id: string;
  stream_key: NewsStreamKey;
  last_checked_at: string;
  last_reported_at: string | null;
}

export class NewsRepository {
  private readonly hasSeenStmt: Database.Statement;
  private readonly insertSeenStmt: Database.Statement;
  private readonly pruneOldStmt: Database.Statement;
  private readonly getReportStateStmt: Database.Statement;
  private readonly upsertReportStateStmt: Database.Statement;

  constructor(private readonly db: Database.Database) {
    this.hasSeenStmt = this.db.prepare('SELECT 1 FROM seen_news_items WHERE item_key = ?');
    this.insertSeenStmt = this.db.prepare(
      `INSERT OR IGNORE INTO seen_news_items (item_key, category, published_at, seen_at)
       VALUES (?, ?, ?, ?)`
    );
    this.pruneOldStmt = this.db.prepare('DELETE FROM seen_news_items WHERE seen_at < ?');
    this.getReportStateStmt = this.db.prepare(
      `SELECT guild_id, stream_key, last_checked_at, last_reported_at
       FROM news_report_state
       WHERE guild_id = ? AND stream_key = ?`
    );
    this.upsertReportStateStmt = this.db.prepare(
      `INSERT INTO news_report_state (guild_id, stream_key, last_checked_at, last_reported_at)
       VALUES (?, ?, ?, ?)
       ON CONFLICT(guild_id, stream_key) DO UPDATE SET
         last_checked_at = excluded.last_checked_at,
         last_reported_at = COALESCE(excluded.last_reported_at, news_report_state.last_reported_at)`
    );
  }

  getReportState(guildId: string, streamKey: NewsStreamKey): NewsReportState | null {
    const row = this.getReportStateStmt.get(guildId, streamKey) as NewsReportStateRow | undefined;
    if (!row) {
      return null;
    }
    return {
      guildId: row.guild_id,
      streamKey: row.stream_key,
      lastCheckedAt: row.last_checked_at,
      lastReportedAt: row.last_reported_at,
    };
  }

  recordReportRun(guildId: string, streamKey: NewsStreamKey, now: Date, sent: boolean): void {
    const nowIso = now.toISOString();
    this.upsertReportStateStmt.run(guildId, streamKey, nowIso, sent ? nowIso : null);
  }

  hasSeen(itemKey: string): boolean {
    return this.hasSeenStmt.get(itemKey) !== undefined;
  }

  hasSeenAny(itemKeys: readonly string[], start = 0): boolean {
    for (let i = start; i < itemKeys.length; i++) {
      if (this.hasSeen(itemKeys[i]!)) return true;
    }
    return false;
  }

  markSeen(
    itemKey: string,
    category: NewsCategory,
    publishedAt: string,
    now: Date = new Date()
  ): boolean {
    const result = this.insertSeenStmt.run(itemKey, category, publishedAt, now.toISOString());
    return result.changes > 0;
  }

  markSeenMany(
    entries: ReadonlyArray<{
      itemKeys: readonly string[];
      category: NewsCategory;
      publishedAt: string;
    }>,
    now: Date = new Date()
  ): number {
    if (entries.length === 0) {
      return 0;
    }
    const seenAtIso = now.toISOString();
    let inserted = 0;
    const insertAll = this.db.transaction(() => {
      for (const entry of entries) {
        for (const key of entry.itemKeys) {
          const result = this.insertSeenStmt.run(key, entry.category, entry.publishedAt, seenAtIso);
          inserted += result.changes;
        }
      }
    });
    insertAll();
    return inserted;
  }

  pruneOlderThanDays(days: number = SEEN_NEWS_RETENTION_DAYS, now: Date = new Date()): number {
    const cutoffIso = new Date(now.getTime() - days * 24 * 60 * 60 * 1000).toISOString();
    const result = this.pruneOldStmt.run(cutoffIso);
    return result.changes;
  }
}
