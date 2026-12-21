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

export class NewsRepository {
  private readonly hasSeenStmt: Database.Statement;
  private readonly insertSeenStmt: Database.Statement;
  private readonly pruneOldStmt: Database.Statement;

  constructor(private readonly db: Database.Database) {
    this.hasSeenStmt = this.db.prepare('SELECT 1 FROM seen_news_items WHERE item_key = ?');
    this.insertSeenStmt = this.db.prepare(
      `INSERT OR IGNORE INTO seen_news_items (item_key, category, published_at, seen_at)
       VALUES (?, ?, ?, ?)`
    );
    this.pruneOldStmt = this.db.prepare('DELETE FROM seen_news_items WHERE seen_at < ?');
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
