CREATE TABLE IF NOT EXISTS news_report_state (
  guild_id TEXT NOT NULL,
  stream_key TEXT NOT NULL,
  last_checked_at TEXT NOT NULL,
  last_reported_at TEXT,
  PRIMARY KEY (guild_id, stream_key)
);
