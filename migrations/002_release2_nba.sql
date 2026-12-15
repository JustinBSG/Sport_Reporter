ALTER TABLE server_settings ADD COLUMN news_channel_id TEXT;

CREATE TABLE IF NOT EXISTS seen_news_items (
  item_key TEXT PRIMARY KEY,
  category TEXT NOT NULL,
  published_at TEXT NOT NULL,
  seen_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_seen_news_seen_at
  ON seen_news_items (seen_at);
