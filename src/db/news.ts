import type Database from 'better-sqlite3';

export type NewsCategory =
  | 'transaction'
  | 'shams_trade'
  | 'team_news'
  | 'referee_l2m'
  | 'lol_news'
  | 'lol_trade';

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

  markSeen(
    itemKey: string,
    category: NewsCategory,
    publishedAt: string,
    now: Date = new Date()
  ): boolean {
    const result = this.insertSeenStmt.run(itemKey, category, publishedAt, now.toISOString());
    return result.changes > 0;
  }

  pruneOlderThanDays(days: number = 14, now: Date = new Date()): number {
    const cutoffIso = new Date(now.getTime() - days * 24 * 60 * 60 * 1000).toISOString();
    const result = this.pruneOldStmt.run(cutoffIso);
    return result.changes;
  }
}
